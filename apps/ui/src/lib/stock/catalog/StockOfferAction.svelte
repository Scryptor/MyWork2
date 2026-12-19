<script module lang="ts">
	import type { StockOffer } from '$api/StockOffer';
	import type { StockItem } from '$api/StockItem';
	export type OfferAction = { offer: StockOffer } & (
		| { kind: 'link'; item: StockItem }
		| { kind: 'unlink'; item?: StockItem }
		| { kind: 'hide' | 'restore'; item?: never }
	);
</script>

<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import { errorReason } from '#lib/api/client.js';
	import { getStockItem } from '#lib/api/stock.js';
	import { setStockOfferLink, updateStockOffer } from '#lib/api/stock-catalog.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import type { StockEditor } from '../editor.svelte.js';
	import { STOCK_FIELDS } from '../fields.js';
	import { changedFields, reloadOffer } from './offer-changes.js';
	import { offerPrice, supplierCode } from './offer-text.js';
	import OfferConflict from './OfferConflict.svelte';

	let {
		command,
		editor,
		onclose,
		onsaved,
		onrefresh
	}: {
		command: OfferAction;
		editor?: StockEditor;
		onclose: () => void;
		onsaved: (row: StockOffer) => void;
		onrefresh: () => void;
	} = $props();

	const t = ru.stock.catalog;
	const kind = untrack(() => command.kind);
	const link = kind === 'link';
	const title = {
		hide: 'Скрыть предложение?',
		restore: 'Вернуть предложение?',
		link: 'Связать предложение с позицией?',
		unlink: 'Отвязать предложение?'
	}[kind];
	const description = {
		hide: 'Предложение исчезнет из подсказок. Связь с позицией сохранится.',
		restore: 'Предложение снова появится в справочнике и подсказках.',
		link: 'Цена, название и остатки позиции сохранятся.',
		unlink: 'Предложение останется в справочнике. Позиция и её остатки сохранятся.'
	}[kind];
	const action = { hide: 'Скрыть', restore: 'Вернуть', link: t.link, unlink: t.unlink }[kind];
	let offer = $state.raw(untrack(() => command.offer));
	let item = $state.raw(untrack(() => command.item));
	let changes = $state.raw<string[] | null>(null);
	let problem = $state('');
	let blocked = $state(false);
	let busy = false;
	const controller = new AbortController();
	const signal = controller.signal;
	onDestroy(() => controller.abort());

	async function write() {
		if (kind === 'hide' || kind === 'restore')
			return updateStockOffer(offer.id, offer.version, { hidden: kind === 'hide' });
		const send = (version: number) =>
			setStockOfferLink(offer.id, {
				version: offer.version,
				target: link && item ? { id: item.id, version } : null
			});
		const ed = editor;
		const seen = item;
		if (!ed || !seen) return send(seen?.version ?? 0);
		// Версия предложения не является версией позиции. Запись идёт через
		// очередь редактора и не повторяется автоматически при 409.
		let result: StockOffer | undefined;
		await ed.run(
			async (version) => {
				signal.throwIfAborted();
				result = await send(version);
				return ed.item;
			},
			{ expectedVersion: seen.version }
		);
		return result!;
	}

	async function review() {
		onrefresh();
		const fresh = await reloadOffer(offer, signal);
		if (!fresh) {
			blocked = true;
			problem = t.notFound;
			return;
		}
		const lines = changedFields(offer, fresh);
		if (item) {
			const next = editor?.item ?? (await getStockItem(item.id, signal));
			if (item.display_name !== next.display_name)
				lines.push(
					ru.stock.article(item.id) + ' · ' + item.display_name + ' → ' + next.display_name
				);
			// При ручном наименовании смена модели в display_name не отражается.
			for (const field of ['brand', 'model', 'color'] as const) {
				if (item[field] !== next[field])
					lines.push(
						STOCK_FIELDS[field] +
							' позиции · ' +
							(item[field] || '—') +
							' → ' +
							(next[field] || '—')
					);
			}
			if (item.price !== next.price)
				lines.push('Цена позиции · ' + offerPrice(item.price) + ' → ' + offerPrice(next.price));
			if (item.quantity !== next.quantity)
				lines.push(
					'Остаток · ' + ru.stock.pieces(item.quantity) + ' → ' + ru.stock.pieces(next.quantity)
				);
			item = next;
		}
		if (
			(kind === 'link' && (fresh.hidden || fresh.link.kind !== 'free')) ||
			(kind === 'unlink' &&
				((fresh.link.kind !== 'live' && fresh.link.kind !== 'deleted') ||
					(offer.link.kind !== 'live' && offer.link.kind !== 'deleted') ||
					fresh.link.id !== offer.link.id)) ||
			(kind === 'hide' && fresh.hidden) ||
			(kind === 'restore' && !fresh.hidden)
		) {
			blocked = true;
			problem = 'Действие больше недоступно. Проверьте предложение в справочнике.';
		}
		changes = lines;
		offer = fresh;
	}

	async function confirm() {
		if (busy) return false;
		if (blocked) return true;
		busy = true;
		problem = '';
		try {
			const result = await write();
			if (!signal.aborted) onsaved(result);
			return true;
		} catch (e) {
			if (signal.aborted) return false;
			if (isConflict(e)) {
				try {
					await review();
				} catch (readError) {
					blocked = true;
					problem = errorReason(readError);
				}
			} else problem = errorReason(e);
			return false;
		} finally {
			busy = false;
		}
	}
</script>

<ConfirmDialog
	bind:open={() => true, (v) => !v && onclose()}
	{title}
	{description}
	tone={blocked || kind === 'restore' || link ? 'primary' : 'danger'}
	confirmLabel={blocked ? ru.common.understood : action}
	onconfirm={confirm}
>
	{#snippet details()}
		<div class="confirm">
			<OfferConflict {changes} {problem} />
			<strong>{offer.name}</strong>
			<div class="stock-offer-muted">{supplierCode(offer)} · {offerPrice(offer.price)}</div>
			{#if item}
				<div>{ru.stock.article(item.id)} · <strong>{item.display_name}</strong></div>
				<div class="stock-offer-muted">
					{[item.brand, item.model, item.color, offerPrice(item.price)].filter(Boolean).join(' · ')}
				</div>
			{:else if offer.link.kind === 'live' || offer.link.kind === 'deleted'}
				<div>
					{ru.stock.article(offer.link.id)} · {offer.link.kind === 'live'
						? offer.link.display_name
						: ru.stock.gone}
				</div>
			{/if}
		</div>
	{/snippet}
</ConfirmDialog>

<style>
	.confirm {
		display: grid;
		gap: var(--space-1);
		margin-top: var(--space-3);
		overflow-wrap: anywhere;
	}
</style>
