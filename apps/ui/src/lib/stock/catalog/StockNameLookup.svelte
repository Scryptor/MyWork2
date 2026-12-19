<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Info from '@lucide/svelte/icons/info';
	import Link2 from '@lucide/svelte/icons/link-2';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import type { NewStockItem } from '$api/NewStockItem';
	import type { StockOffer } from '$api/StockOffer';
	import { listStockOffers } from '#lib/api/stock-catalog.js';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import LookupInput from '#lib/ui/LookupInput.svelte';
	import { MAX_TEXT_CHARS, STOCK_FIELDS } from '../fields.js';
	import { offerDraft } from './offer-draft.js';
	import { linkText, offerPrice, supplierCode } from './offer-text.js';
	import './catalog.css';

	let {
		form = $bindable(),
		ref = $bindable(null),
		selected,
		placeholder,
		locked,
		priceInvalid,
		error,
		offerError,
		onselect,
		onprice,
		onopenitem,
		onshowdeleted
	}: {
		form: NewStockItem;
		ref: HTMLInputElement | null;
		selected: StockOffer | null;
		placeholder: string;
		locked: boolean;
		priceInvalid: boolean;
		error?: string;
		offerError?: string;
		onselect: (offer: StockOffer | null) => void;
		onprice: (price: number) => void;
		onopenitem?: (id: number) => void;
		onshowdeleted?: (id: number) => void;
	} = $props();

	const t = ru.stock.catalog;
	const hint = $derived(
		!form.name.trim() && placeholder ? 'По полям запчасти · ' + placeholder : undefined
	);
	const differences = $derived(selected ? offerDraft(form, selected).differences : []);
	let leaving = $state.raw<StockOffer | null>(null);
	// В пустой строке вводят поисковый фрагмент. При возврате к уже заполненной
	// форме даже название меняется только отдельной кнопкой.
	let fromEmpty = false;

	async function lookup(query: string, signal: AbortSignal) {
		if (selected || Array.from(query).length > MAX_TEXT_CHARS) return [];
		return (await listStockOffers({ query, limit: 20, offset: 0 }, signal)).items;
	}

	function unavailable(row: StockOffer) {
		const kind = row.link.kind;
		return (
			row.hidden ||
			kind === 'unavailable' ||
			(kind === 'deleted' && (!app.can('stock_delete') || !onshowdeleted)) ||
			(kind === 'live' && !onopenitem)
		);
	}

	function pick(row: StockOffer) {
		if (locked || selected || unavailable(row)) return;
		if (row.link.kind !== 'free') {
			leaving = row;
			return;
		}
		const source = fromEmpty ? { ...form, name: '' } : form;
		form = offerDraft(source, row).draft;
		fromEmpty = false;
		onselect(row);
	}
	function openLinked() {
		if (!leaving || locked) return;
		const link = leaving.link;
		leaving = null;
		if (link.kind === 'live') onopenitem?.(link.id);
		else if (link.kind === 'deleted' && app.can('stock_delete')) onshowdeleted?.(link.id);
	}
</script>

<div class="name" onfocusin={() => (fromEmpty = !form.name.trim())}>
	<LookupInput
		label={STOCK_FIELDS.name}
		listLabel={t.title}
		manualLabel="Продолжить вручную"
		{placeholder}
		{hint}
		{error}
		bind:ref
		bind:value={
			() => form.name,
			(value) => {
				if (!value.trim() || !form.name.trim()) fromEmpty = true;
				form.name = value;
			}
		}
		disabled={locked}
		searchOnFocus={false}
		{lookup}
		optionDisabled={unavailable}
		onpick={pick}
	>
		{#snippet suffix()}<ChevronDown size={16} aria-hidden="true" />{/snippet}
		{#snippet heading()}
			<div class="stock-offer-line heading"><span>Из справочника</span><span>{t.price}</span></div>
		{/snippet}
		{#snippet option(row)}
			<span class="suggestion">
				<span class="stock-offer-line"
					><strong>{row.name}</strong><span class="num">{offerPrice(row.price)}</span></span
				>
				<span class="stock-offer-line stock-offer-muted">
					<span>{supplierCode(row)}</span>
					<strong class="action">{linkText(row)}</strong>
				</span>
			</span>
		{/snippet}
	</LookupInput>
</div>
{#if selected}
	{@const row = selected}
	<div class="chosen">
		<div class="stock-offer-line">
			<strong><Link2 size={16} aria-hidden="true" /> {supplierCode(row)}</strong>
			<Button size="sm" variant="ghost" disabled={locked} onclick={() => onselect(null)}
				>{t.remove}</Button
			>
		</div>
		<div>{row.name}</div>
		{#if row.category_path}<div class="stock-offer-muted">
				Категория поставщика · {row.category_path}
			</div>{/if}
		{#if row.price !== null}
			<div class="stock-offer-actions">
				<span class="stock-offer-muted"
					>{t.price} · <strong class="num">{offerPrice(row.price)}</strong></span
				>
				{#if priceInvalid || row.price !== form.price}
					<Button size="sm" variant="ghost" disabled={locked} onclick={() => onprice(row.price!)}
						>{t.takePrice}</Button
					>
				{/if}
			</div>
		{/if}
		{#each differences as field (field)}
			{#if field !== 'price'}
				<div class="stock-offer-actions">
					<span class="stock-offer-muted"
						>{STOCK_FIELDS[field]} · {form[field]} → <strong>{row[field]}</strong></span
					>
					<Button
						size="sm"
						variant="ghost"
						aria-label={'Заменить поле «' + STOCK_FIELDS[field] + '»'}
						disabled={locked}
						onclick={() => (form[field] = row[field])}>Заменить</Button
					>
				</div>
			{/if}
		{/each}
		{#if offerError}
			<div tabindex="-1" role="alert" class="stock-offer-issue problem">
				<TriangleAlert size={16} aria-hidden="true" />{offerError}
			</div>
		{/if}
	</div>
{:else if !hint}
	<div class="stock-offer-issue stock-offer-muted">
		<Info size={16} aria-hidden="true" />Можно ввести своё название или выбрать предложение. Цена
		переносится отдельно.
	</div>
{/if}

<ConfirmDialog
	bind:open={() => !!leaving, (v) => !v && (leaving = null)}
	title="Закрыть форму и перейти к позиции?"
	description="Введённые данные пропадут. Чтобы сначала сохранить позицию вручную, нажмите «Отмена»."
	confirmLabel={leaving ? linkText(leaving) : t.open}
	onconfirm={openLinked}
>
	{#snippet details()}
		{#if leaving}
			<p class="linked">
				{leaving.link.kind === 'live' ? leaving.link.display_name : leaving.name}
			</p>
		{/if}
	{/snippet}
</ConfirmDialog>

<style>
	.name {
		min-width: 0;
	}
	.linked {
		overflow-wrap: anywhere;
	}
	:global(.lookup-list):has(.heading) {
		width: max(var(--bits-combobox-anchor-width), min(22rem, 100vw - 2 * var(--space-4)));
		overflow-wrap: anywhere;
	}
	:global(.lookup-list):has(.heading) :global(.mw-option) {
		border-top: 1px solid var(--border);
		padding-block: var(--space-2);
		min-height: var(--touch-target);
		box-sizing: border-box;
	}
	:global(.lookup-list):has(.heading) :global(.mw-option > span) {
		width: 100%;
	}
	:global(.lookup-list):has(.heading) :global(.mw-option[data-highlighted]) {
		background: var(--accent-soft);
	}
	:global(.lookup-list):has(.heading) :global(.mw-option[data-value='manual']) {
		color: var(--accent-text);
		font-weight: 500;
	}
	.suggestion,
	.chosen {
		display: grid;
		gap: var(--space-1);
	}
	.heading {
		color: var(--text-2);
		background: var(--surface-2);
		padding: var(--space-2);
		font-size: var(--text-sm);
	}
	.action,
	.chosen :global(svg) {
		color: var(--accent-text);
	}
	.chosen {
		border-radius: var(--radius-md);
		background: var(--surface-2);
		padding: var(--space-2) var(--space-3);
	}
	.problem,
	.problem :global(svg) {
		color: var(--danger-text);
	}
</style>
