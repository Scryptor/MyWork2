<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import Network from './Network.svelte';
	let {
		manage = false,
		openMode = false,
		settings = false
	}: { manage?: boolean; openMode?: boolean; settings?: boolean } = $props();
</script>

<Tooltip.Provider>
	<Network {manage} {openMode} {settings} />
</Tooltip.Provider>
