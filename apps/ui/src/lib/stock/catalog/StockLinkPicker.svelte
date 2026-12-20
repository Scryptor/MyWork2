<script lang="ts">
	import type { StockOffer } from '$api/StockOffer';
	import type { StockItem } from '$api/StockItem';
	import { ru } from '#lib/i18n/ru.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import CatalogSearch, { itemSearch } from './CatalogSearch.svelte';
	import { offersPage } from './catalog-list.svelte.js';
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
	const offerLine = (row: StockOffer) => ({
		title: row.name,
		details: supplierCode(row),
		price: offerPrice(row.price)
	});
</script>

<Dialog open {onclose} size="lg" title={byItem ? t.linkOffer : t.linkItem}>
	<div class="picker">
		<div>
			<strong>{'display_name' in source ? source.display_name : source.name}</strong>
			<div class="stock-offer-muted">
				{'display_name' in source ? ru.stock.article(source.id) : supplierCode(source)}
			</div>
		</div>
		{#if 'display_name' in source}
			{@const item = source}
			<CatalogSearch
				load={(q, signal) => offersPage({ ...q, linked: false }, signal)}
				label={t.search}
				placeholder={t.placeholder}
				line={offerLine}
				onpick={(offer) => onpick(offer, item)}
			/>
		{:else}
			{@const offer = source}
			<CatalogSearch {...itemSearch} onpick={(item) => onpick(offer, item)} />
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
</style>
