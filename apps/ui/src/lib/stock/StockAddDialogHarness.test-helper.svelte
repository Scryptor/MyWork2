<!-- The add dialog for unit tests: the tooltips of its hints need their provider, as in the app. -->
<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { NewStockItem } from '$api/NewStockItem';
	import type { StockOffer } from '$api/StockOffer';
	import type { StockCategory } from '$api/StockCategory';
	import StockAddDialog from './StockAddDialog.svelte';

	let {
		legacyPending = false,
		pendingImportId,
		onrefreshlegacy,
		oncheck,
		offer,
		onopenitem,
		seed,
		sourceId,
		preferredPoint,
		categories = [],
		categoryId = null
	}: {
		legacyPending?: boolean;
		pendingImportId?: number | null;
		onrefreshlegacy?: () => Promise<void>;
		oncheck?: () => void;
		offer?: StockOffer;
		onopenitem?: (id: number) => void;
		seed?: NewStockItem;
		sourceId?: number;
		preferredPoint?: number | null;
		categories?: StockCategory[];
		categoryId?: number | null;
	} = $props();
	let open = $state(true);
	let created = $state('');
	let series = $state(false);
</script>

<Tooltip.Provider>
	<StockAddDialog
		bind:open
		{legacyPending}
		{pendingImportId}
		{onrefreshlegacy}
		{oncheck}
		{offer}
		{onopenitem}
		{seed}
		{sourceId}
		{preferredPoint}
		{categories}
		{categoryId}
		oncreated={(item, again) => {
			created = String(item.id);
			series = again;
		}}
	/>
	<output data-testid="created" data-series={String(series)}>{created}</output>
</Tooltip.Provider>
