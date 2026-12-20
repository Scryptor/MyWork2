<script lang="ts">
	import type { StockItemRef } from '$api/StockItemRef';
	import Dialog from '#lib/ui/Dialog.svelte';
	import CatalogSearch, { itemSearch } from '../catalog/CatalogSearch.svelte';

	let { onclose, onpick }: { onclose: () => void; onpick: (target: StockItemRef) => void } =
		$props();
</script>

<Dialog open {onclose} title="Связать с позицией" size="lg">
	<CatalogSearch {...itemSearch} onpick={({ id, version }) => onpick({ id, version })} />
</Dialog>
