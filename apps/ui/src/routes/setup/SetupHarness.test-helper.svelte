<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import Setup from './+page.svelte';
</script>

<Tooltip.Provider>
	<Setup data={{ canStartVps: true, legacyCashReviewSupported: true }} />
</Tooltip.Provider>
