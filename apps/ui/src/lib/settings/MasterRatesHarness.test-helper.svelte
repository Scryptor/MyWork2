<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import MasterRates from './MasterRates.svelte';

	let { disabled = false }: { disabled?: boolean } = $props();
</script>

<Tooltip.Provider>
	<MasterRates {disabled} />
</Tooltip.Provider>
