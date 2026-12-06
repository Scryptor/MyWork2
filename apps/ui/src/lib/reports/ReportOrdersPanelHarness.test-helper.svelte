<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { ComponentProps } from 'svelte';
	import ReportOrdersPanel from './ReportOrdersPanel.svelte';

	let props: ComponentProps<typeof ReportOrdersPanel> = $props();
</script>

<Tooltip.Provider>
	<ReportOrdersPanel {...props} />
</Tooltip.Provider>
