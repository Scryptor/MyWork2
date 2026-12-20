<script lang="ts">
	import { onDestroy, tick, untrack } from 'svelte';
	import type { StockOffer } from '$api/StockOffer';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { updateStockOffer } from '#lib/api/stock-catalog.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { MAX_STOCK_PRICE, MAX_TEXT_CHARS, stockFieldMessage } from '../fields.js';
	import { changedFields, matchingOffer, offerPatch, reloadOffer } from './offer-changes.js';
	import { offerFields, offerPrice, textFields, linkText } from './offer-text.js';
	import OfferConflict from './OfferConflict.svelte';
	import './catalog.css';

	let {
		offer,
		onclose,
		onsaved
	}: { offer: StockOffer; onclose: () => void; onsaved: (row: StockOffer) => void } = $props();
	const t = ru.stock.catalog;
	// Обновление списка в фоне не меняет ни версию редактирования, ни введённый текст.
	let original = $state.raw(untrack(() => offer));
	let draft = $state(untrack(() => ({ ...offer })));
	let priceInvalid = $state(false);
	let busy = $state(false);
	let discard = $state(false);
	let collision = $state.raw<StockOffer | null>(null);
	let matched = $state.raw<StockOffer | null>(null);
	let changes = $state.raw<string[] | null>(null);
	let problem = $state('');
	let errors = $state<Record<string, string>>({});
	let form = $state<HTMLDivElement>();
	const controller = new AbortController();
	const signal = controller.signal;
	onDestroy(() => controller.abort());
	const patch = $derived(offerPatch(original, draft));
	const changed = $derived(Object.keys(patch).length > 0 || priceInvalid);

	function close() {
		if (busy || discard) return;
		if (changed) discard = true;
		else onclose();
	}

	function validate() {
		const next: Record<string, string> = {};
		for (const field of textFields) {
			const limit = field === 'category_path' ? 1000 : MAX_TEXT_CHARS;
			if (Array.from(draft[field].trim()).length > limit)
				next[field] = ru.stock.errors.tooLong(offerFields[field], limit);
		}
		if (!draft.name.trim()) next.name = 'Введите наименование';
		errors = next;
		return !Object.keys(next).length && !priceInvalid;
	}

	async function focusError() {
		await tick();
		const target = form?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? form;
		target?.focus();
		target?.scrollIntoView?.({ block: 'nearest' });
	}

	async function openMatch() {
		if (!collision || busy) return;
		busy = true;
		try {
			const found = await matchingOffer(collision, signal);
			if (found && found.id !== original.id) matched = found;
			else problem = t.notFound;
		} catch (e) {
			if (!signal.aborted) problem = errorReason(e);
		} finally {
			busy = false;
		}
	}

	$effect(() => submitShortcut(() => void save()));
	async function save() {
		if (busy || discard || matched) return;
		changes = null;
		problem = '';
		collision = null;
		if (!validate()) return focusError();
		if (!changed) return onclose();
		const own = patch;
		busy = true;
		try {
			const saved = await updateStockOffer(original.id, original.version, own);
			if (!signal.aborted) onsaved(saved);
			return;
		} catch (e) {
			if (signal.aborted) return;
			if (isConflict(e)) {
				try {
					const fresh = await reloadOffer(original, signal);
					if (fresh) {
						changes = changedFields(original, fresh);
						original = fresh;
						draft = { ...fresh, ...own };
					} else problem = t.notFound;
				} catch (error) {
					if (!signal.aborted) problem = errorReason(error);
				}
			} else if (e instanceof ApiError && e.body?.fields?.length) {
				for (const { field, code, message } of e.body.fields) {
					if (Object.hasOwn(offerFields, field) || field === 'price')
						errors[field] = message || errorReason(e);
					else problem = message || errorReason(e);
					if (
						(field === 'name' || field === 'sku') &&
						(code === 'duplicate' || code === 'duplicate_hidden')
					)
						collision = { ...draft, hidden: code === 'duplicate_hidden' };
				}
			} else problem = errorReason(e);
		} finally {
			busy = false;
		}
		if (!signal.aborted) await focusError();
	}
</script>

<Dialog
	bind:open={() => true, (v) => !v && close()}
	title="Изменить предложение"
	size="lg"
	dismissible={!busy}
>
	<div class="edit" tabindex="-1" bind:this={form}>
		<OfferConflict {changes} {problem} />
		{#if collision}
			<div class="stock-offer-actions">
				<Button disabled={busy} onclick={openMatch}>Открыть совпадение</Button>
			</div>
		{/if}
		<div class="fields">
			{#each textFields as field (field)}
				<div class:full={field === 'name' || field === 'category_path'}>
					<TextInput
						label={offerFields[field]}
						bind:value={draft[field]}
						autocomplete="off"
						disabled={busy}
						error={errors[field]}
					/>
				</div>
			{/each}
			<MoneyInput
				label={t.price}
				max={MAX_STOCK_PRICE}
				rangeError={stockFieldMessage('price', 'out_of_range')}
				bind:value={draft.price}
				bind:invalid={priceInvalid}
				disabled={busy}
				error={errors.price}
			/>
		</div>
		<span class="stock-offer-muted"
			>Изменения касаются только предложения. Цена позиции и остатки сохранятся.</span
		>
	</div>
	{#snippet footer()}
		<div class="stock-offer-actions">
			<Button disabled={busy} onclick={close}>{ru.common.cancel}</Button>
			<Button variant="primary" aria-label="Сохранить" {busy} disabled={busy} onclick={save}
				>Сохранить</Button
			>
		</div>
	{/snippet}
</Dialog>
<ConfirmDialog
	bind:open={discard}
	title={ru.stock.entry.discardTitle}
	description="Изменения предложения пропадут."
	confirmLabel={ru.stock.entry.discard}
	onconfirm={onclose}
/>

{#if matched}
	<Dialog open title="Совпадение в справочнике" onclose={() => (matched = null)}>
		<div class="edit">
			{#if matched.hidden}<strong>{t.hidden}</strong>{/if}
			{#each textFields as field (field)}
				{#if matched[field]}
					<div>
						<div class="stock-offer-muted">{offerFields[field]}</div>
						<strong>{matched[field]}</strong>
					</div>
				{/if}
			{/each}
			<div>{t.price} · {offerPrice(matched.price)}</div>
			{#if matched.link.kind !== 'free'}<div>
					{matched.link.kind === 'live' ? ru.stock.article(matched.link.id) : linkText(matched)}
				</div>{/if}
		</div>
		{#snippet footer()}<Button onclick={() => (matched = null)}>Вернуться к правке</Button
			>{/snippet}
	</Dialog>
{/if}

<style>
	.edit,
	.fields {
		display: grid;
		gap: var(--space-3);
		grid-template-columns: minmax(0, 1fr);
		overflow-wrap: anywhere;
	}
	.fields {
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 14rem), 1fr));
	}
	.full {
		grid-column: 1 / -1;
	}
</style>
