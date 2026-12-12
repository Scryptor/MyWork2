<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import Network from './Network.svelte';
	let { manage = false, openMode = false }: { manage?: boolean; openMode?: boolean } = $props();
</script>

<Tooltip.Provider>
	<Network {manage} {openMode} />
</Tooltip.Provider>
