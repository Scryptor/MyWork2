<script module lang="ts">
	import type { StockItem } from '$api/StockItem';
	import { listStock } from '#lib/api/stock.js';
	import type { Page, Paged } from '#lib/app/paged-list.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { offerPrice } from './offer-text.js';

	type Query = Paged & { query: string };
	export const itemSearch = {
		label: 'Поиск по всему складу',
		placeholder: 'Артикул или название позиции',
		load: (q: Query, signal?: AbortSignal) => listStock({ ...q, as_text: true }, signal),
		line: (row: StockItem) => ({
			title: row.display_name,
			details: [ru.stock.article(row.id), row.brand, row.model, row.color]
				.filter(Boolean)
				.join(' · '),
			price: offerPrice(row.price)
		})
	};
</script>

<script lang="ts" generics="Row extends { id: number }">
	import Search from '@lucide/svelte/icons/search';
	import Button from '#lib/ui/Button.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { catalogList } from './catalog-list.svelte.js';
	import './catalog.css';

	let {
		load,
		label,
		placeholder,
		line,
		onpick
	}: {
		load: (query: Query, signal?: AbortSignal) => Promise<Page<Row>>;
		label: string;
		placeholder: string;
		line: (row: Row) => { title: string; details: string; price: string };
		onpick: (row: Row) => void;
	} = $props();

	// Пользователь вводит запрос сам. Содержимое прайса не подставляем в URL поиска.
	let search = $state('');
	const results = catalogList<Row, Query>(
		() => ({ query: search.trim() }),
		(q, signal) => load(q, signal)
	);
	const list = $derived(results.list);
</script>

<div class="search">
	<TextInput
		type="search"
		ariaLabel={label}
		{placeholder}
		autocomplete="off"
		bind:value={search}
		error={results.tooLong ? 'Введите не больше 200 знаков' : undefined}
	>
		{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
	</TextInput>
	{#each list.rows as row (row.id)}
		{@const item = line(row)}
		<Button variant="ghost" class="stock-offer-pick" onclick={() => onpick(row)}>
			<strong>{item.title}</strong>
			<span class="stock-offer-line stock-offer-muted">
				<span>{item.details}</span>
				<span class="num">{item.price}</span>
			</span>
		</Button>
	{/each}
	{#if list.error}
		<div role="alert">{list.error.message}</div>
		<Button onclick={results.retry}>{ru.common.retry}</Button>
	{:else if !results.tooLong}
		{#if results.loading}<span role="status">{ru.common.loading}</span>
		{:else if list.total > list.rows.length}<Button onclick={list.loadMore}
				>{ru.stock.catalog.more}</Button
			>
		{:else if !list.total}<span role="status">{ru.common.nothingFound}</span>{/if}
	{/if}
</div>

<style>
	.search {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.search :global(.stock-offer-pick) {
		border-top: 1px solid var(--border);
		text-align: left;
		padding: var(--space-2);
	}
	.search :global(.stock-offer-pick .inner),
	.search :global(.stock-offer-pick .text) {
		width: 100%;
	}
	.search :global(.stock-offer-pick .text) {
		display: grid;
		gap: var(--space-1);
	}
	:global([data-width='xs']) .search :global(:is(.btn, .mw-box)) {
		min-height: var(--touch-target);
	}
</style>
