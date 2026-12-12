<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { ComponentProps } from 'svelte';
	import StockFields from './StockFields.svelte';
	let props: ComponentProps<typeof StockFields> = $props();
</script>

<Tooltip.Provider><StockFields {...props} /></Tooltip.Provider>
