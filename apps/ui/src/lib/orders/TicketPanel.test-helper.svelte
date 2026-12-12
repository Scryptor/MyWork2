<script lang="ts">
	import { onDestroy } from 'svelte';
	import type { MobileTarget } from '$api/MobileTarget';
	let { target, onclose }: { target: MobileTarget; onclose?: () => void } = $props();
	onDestroy(() => onclose?.());
</script>

<output>{JSON.stringify(target)}</output>
