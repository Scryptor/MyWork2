<script lang="ts">
	import Search from '@lucide/svelte/icons/search';
	import type { StockOffer } from '$api/StockOffer';
	import type { StockItem } from '$api/StockItem';
	import { listStock } from '#lib/api/stock.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { catalogList, offersPage } from './catalog-list.svelte.js';
	import { offerPrice, supplierCode } from './offer-text.js';
	import './catalog.css';

	let {
		source,
		onpick,
		onclose
	}: {
		source: StockItem | StockOffer;
		onpick: (offer: StockOffer, item: StockItem) => void;
		onclose: () => void;
	} = $props();
	const t = ru.stock.catalog;
	const byItem = $derived('display_name' in source);
	let search = $state('');
	const results = catalogList<
		StockOffer | StockItem,
		{ query: string; limit?: number; offset?: number }
	>(
		() => ({ query: search.trim() }),
		(q, signal) =>
			byItem
				? offersPage({ ...q, linked: false }, signal)
				: listStock({ ...q, as_text: true }, signal)
	);
	const list = $derived(results.list);

	function pick(row: StockOffer | StockItem) {
		if ('display_name' in source && 'link' in row) onpick(row, source);
		else if ('link' in source && 'display_name' in row) onpick(source, row);
	}
</script>

<Dialog open {onclose} size="lg" title={byItem ? t.linkOffer : t.linkItem}>
	<div class="picker">
		<div>
			<strong>{'display_name' in source ? source.display_name : source.name}</strong>
			<div class="stock-offer-muted">
				{'display_name' in source ? ru.stock.article(source.id) : supplierCode(source)}
			</div>
		</div>
		<TextInput
			type="search"
			ariaLabel={byItem ? t.search : 'Поиск по всему складу'}
			placeholder={byItem ? t.placeholder : 'Артикул или название позиции'}
			autocomplete="off"
			bind:value={search}
			error={results.tooLong ? 'Введите не больше 200 знаков' : undefined}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
		</TextInput>
		{#each list.rows as row (row.id)}
			<Button variant="ghost" class="stock-offer-pick" onclick={() => pick(row)}>
				<strong>{'display_name' in row ? row.display_name : row.name}</strong>
				<span class="stock-offer-line stock-offer-muted">
					<span
						>{'display_name' in row
							? [ru.stock.article(row.id), row.brand, row.model, row.color]
									.filter(Boolean)
									.join(' · ')
							: supplierCode(row)}</span
					>
					<span class="num">{offerPrice(row.price)}</span>
				</span>
			</Button>
		{/each}
		{#if list.error}
			<div role="alert">{list.error.message}</div>
			<Button onclick={results.retry}>{ru.common.retry}</Button>
		{:else if !results.tooLong}
			{#if results.loading}<span role="status">{ru.common.loading}</span>
			{:else if list.total > list.rows.length}<Button onclick={list.loadMore}>{t.more}</Button>
			{:else if !list.total}<span role="status">{ru.common.nothingFound}</span>{/if}
		{/if}
	</div>
</Dialog>

<style>
	.picker {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.picker :global(.stock-offer-pick) {
		border-top: 1px solid var(--border);
		text-align: left;
		padding: var(--space-2);
	}
	.picker :global(.stock-offer-pick .inner),
	.picker :global(.stock-offer-pick .text) {
		width: 100%;
	}
	.picker :global(.stock-offer-pick .text) {
		display: grid;
		gap: var(--space-1);
	}
</style>
