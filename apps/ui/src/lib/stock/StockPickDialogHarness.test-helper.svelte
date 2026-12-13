<!-- The pick dialog for unit tests: the parts of an order are given by the test. -->
<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { OrderPartsState } from '#lib/orders/parts.svelte.js';
	import StockPickDialog from './StockPickDialog.svelte';

	let { parts, pointId = null }: { parts: OrderPartsState; pointId?: number | null } = $props();
	let open = $state(true);
</script>

<Tooltip.Provider>
	<button type="button" onclick={() => (open = true)}>Подобрать</button>
	<StockPickDialog bind:open {parts} {pointId} />
	<output data-testid="open">{open}</output>
</Tooltip.Provider>
