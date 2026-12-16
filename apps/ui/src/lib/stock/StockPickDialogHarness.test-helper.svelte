<!-- The pick dialog for unit tests: the parts of an order are given by the test. -->
<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { OrderPartsState } from '#lib/orders/parts.svelte.js';
	import StockPickDialog from './StockPickDialog.svelte';

	let {
		parts,
		pointId = null,
		brand,
		model
	}: { parts: OrderPartsState; pointId?: number | null; brand?: string; model?: string } = $props();
	let open = $state(true);
</script>

<Tooltip.Provider>
	<button type="button" onclick={() => (open = true)}>Подобрать</button>
	<StockPickDialog bind:open {parts} {pointId} {brand} {model} />
	<output data-testid="open">{open}</output>
</Tooltip.Provider>
