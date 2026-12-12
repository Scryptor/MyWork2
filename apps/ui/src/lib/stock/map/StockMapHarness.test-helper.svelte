<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { ComponentProps } from 'svelte';
	import StockMap from './StockMap.svelte';
	let props: ComponentProps<typeof StockMap> = $props();
</script>

<Tooltip.Provider>
	<StockMap {...props} />
</Tooltip.Provider>
