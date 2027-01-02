<!-- The panel of a cell for unit tests: the tooltips need their provider, as in the app. -->
<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { StockRack } from '$api/StockRack';
	import type { StockCellRef } from '$api/StockCellRef';
	import CellPanel from './CellPanel.svelte';

	let {
		racks,
		target = { ref: { rack_id: 2, shelf: 2, cell: 4 }, code: 'B-2-4' },
		canEdit = true,
		onchanged = () => {},
		onopenitem = () => {}
	}: {
		racks: StockRack[];
		target?: { ref: StockCellRef; code: string };
		canEdit?: boolean;
		onchanged?: () => void;
		onopenitem?: (id: number) => void;
	} = $props();
</script>

<Tooltip.Provider>
	<CellPanel
		{target}
		{racks}
		canPlace={() => canEdit}
		onclose={() => {}}
		{onchanged}
		{onopenitem}
	/>
</Tooltip.Provider>
