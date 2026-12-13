<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { ComponentProps } from 'svelte';
	import StockCategoryTree from './StockCategoryTree.svelte';
	let props: ComponentProps<typeof StockCategoryTree> = $props();
</script>

<Tooltip.Provider>
	<StockCategoryTree {...props} />
</Tooltip.Provider>
