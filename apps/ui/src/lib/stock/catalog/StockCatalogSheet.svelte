<script lang="ts">
	import BookOpen from '@lucide/svelte/icons/book-open';
	import FileInput from '@lucide/svelte/icons/file-input';
	import Search from '@lucide/svelte/icons/search';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import { onDestroy, onMount } from 'svelte';
	import type { StockOffer } from '$api/StockOffer';
	import { stockSuppliers } from '#lib/api/stock-catalog.js';
	import { app } from '#lib/app/context.svelte.js';
	import { countLabel } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { catalogList, offersPage, type OfferQuery } from './catalog-list.svelte.js';
	import StockLinkPicker from './StockLinkPicker.svelte';
	import StockOfferAction, { type OfferAction } from './StockOfferAction.svelte';
	import StockOfferDialog from './StockOfferDialog.svelte';
	import StockOfferRow from './StockOfferRow.svelte';
	import './catalog.css';

	let {
		visible = true,
		onadd,
		onimport,
		onopenitem,
		onshowdeleted,
		onchanged,
		onclose
	}: {
		visible?: boolean;
		onimport?: () => void;
		onadd: (offer: StockOffer) => void;
		onopenitem: (id: number) => void;
		onshowdeleted?: (id: number) => void;
		onchanged?: () => void;
		onclose: () => void;
	} = $props();

	const t = ru.stock.catalog;
	const canEdit = $derived(app.can('stock_edit'));
	let search = $state('');
	let supplier = $state<string | null>(null);
	let filter = $state<string | null>('all');
	let suppliers = $state.raw<string[]>([]);
	let supplierError = $state(false);
	let loading: AbortController | undefined;
	let editing = $state.raw<StockOffer | null>(null);
	let linking = $state.raw<StockOffer | null>(null);
	let command = $state.raw<OfferAction | null>(null);
	const choices = $derived.by(() => {
		const names = supplier && !suppliers.includes(supplier) ? [supplier, ...suppliers] : suppliers;
		return [
			{ value: 'all', label: 'Все поставщики' },
			{ value: 'supplier:', label: t.noSupplier },
			...names.map((name) => ({ value: 'supplier:' + name, label: name }))
		];
	});
	const filters = [
		{ value: 'all', label: 'Все связи' },
		{ value: 'free', label: 'Без связи' },
		{ value: 'linked', label: 'Связанные' },
		{ value: 'hidden', label: 'Скрытые' }
	];

	async function loadSuppliers() {
		loading?.abort();
		const signal = (loading = new AbortController()).signal;
		try {
			const rows = await stockSuppliers(signal);
			if (!signal.aborted) {
				suppliers = rows;
				supplierError = false;
			}
		} catch {
			if (!signal.aborted) supplierError = true;
		}
	}
	onMount(() => void loadSuppliers());
	onDestroy(() => loading?.abort());

	function query(): OfferQuery {
		return {
			query: search.trim(),
			...(supplier !== null ? { supplier } : {}),
			...(filter === 'hidden' ? { hidden: true } : {}),
			...(filter === 'free' || filter === 'linked' ? { linked: filter === 'linked' } : {})
		};
	}
	const results = catalogList(query, offersPage, loadSuppliers);
	const list = $derived(results.list);

	export function refresh() {
		results.refresh();
	}

	function saved() {
		command = null;
		editing = null;
		linking = null;
		refresh();
		onchanged?.();
	}
</script>

<Sheet bind:open={() => visible, (v) => !v && onclose()} title={t.title}>
	{#snippet header()}
		<span class="book"><BookOpen size={20} aria-hidden="true" /></span>
	{/snippet}
	<div class="catalog">
		<TextInput
			type="search"
			ariaLabel={t.search}
			placeholder={t.placeholder}
			bind:value={search}
			autocomplete="off"
			error={results.tooLong ? 'Введите не больше 200 знаков' : undefined}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
		</TextInput>
		<div class="filters">
			<Select
				ariaLabel={t.supplier}
				items={choices}
				bind:value={
					() => (supplier === null ? 'all' : 'supplier:' + supplier),
					(v) => (supplier = v?.startsWith('supplier:') ? v.slice('supplier:'.length) : null)
				}
			/>
			<Select ariaLabel="Связь" items={filters} bind:value={filter} />
		</div>
		{#if supplierError}
			<Callout tone="danger">
				<div class="stock-offer-issue">
					<TriangleAlert size={16} aria-hidden="true" />Не удалось получить список поставщиков.
				</div>
				<Button size="sm" onclick={loadSuppliers}>{ru.common.retry}</Button>
			</Callout>
		{/if}
		{#if !results.tooLong}
			<div class="stock-offer-line stock-offer-muted">
				<span class="num" aria-live="polite"
					>{results.loading && !list.rows.length
						? ru.common.loading
						: countLabel(list.total, t.forms)}</span
				>
				{#if onimport && app.stockCatalogSupported && app.can('stock_view') && (app.can('stock_create') || canEdit)}
					<Button icon={FileInput} onclick={onimport}>{ru.stock.load.open}</Button>
				{/if}
			</div>
			<div>
				{#each list.rows as offer (offer.id)}
					<StockOfferRow
						{offer}
						{onadd}
						{onopenitem}
						{onshowdeleted}
						onedit={(row) => (editing = row)}
						onlink={(row) => (linking = row)}
						onaction={(action) => (command = action)}
					/>
				{:else}
					{#if !list.error && !results.loading}<div class="empty">{t.empty}</div>{/if}
				{/each}
			</div>
			{#if list.error}
				<Callout tone="danger"
					>{list.error.message}
					{#snippet actions()}<Button size="sm" onclick={results.retry}>{ru.common.retry}</Button
						>{/snippet}
				</Callout>
			{:else if list.total > list.rows.length}
				<Button busy={list.loading} onclick={list.loadMore}>{t.more}</Button>
			{/if}
		{/if}
	</div>
</Sheet>

{#if canEdit && visible}
	{#if editing}
		<StockOfferDialog offer={editing} onsaved={saved} onclose={() => (editing = null)} />
	{/if}
	{#if linking}
		<StockLinkPicker
			source={linking}
			onpick={(offer, item) => (command = { kind: 'link', offer, item })}
			onclose={() => (linking = null)}
		/>
	{/if}
	{#if command}
		<StockOfferAction
			{command}
			onsaved={saved}
			onrefresh={refresh}
			onclose={() => (command = null)}
		/>
	{/if}
{/if}

<style>
	:global(.mw-sheet:not(.phone)):has(.book) {
		width: min(44rem, 100vw - var(--space-8));
	}
	:global(.mw-dialog-head):has(.book) {
		flex-direction: row;
		align-items: center;
		gap: var(--space-2);
		border-bottom: 1px solid var(--border);
		overflow-wrap: anywhere;
	}
	.book {
		display: flex;
		order: -1;
		color: var(--accent-text);
	}
	:global(.mw-sheet.phone) .book {
		display: none;
	}
	.catalog,
	.filters {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.catalog {
		padding-block: var(--space-2);
		overflow-wrap: anywhere;
	}
	.filters {
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 13rem), 1fr));
	}
	.empty {
		padding-block: var(--space-4);
		text-align: center;
		color: var(--text-2);
	}
</style>
