<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { ComponentProps } from 'svelte';
	import HandoffsReport from './HandoffsReport.svelte';

	let props: ComponentProps<typeof HandoffsReport> = $props();
</script>

<Tooltip.Provider>
	<HandoffsReport {...props} />
</Tooltip.Provider>
