<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import LabelRouting from './LabelRouting.svelte';
	import LabelSettings from './LabelSettings.svelte';
</script>

<Tooltip.Provider><LabelSettings /><LabelRouting /></Tooltip.Provider>
