<script lang="ts">
	import PhonePage from '#lib/mobile/PhonePage.svelte';
</script>

<PhonePage load={() => import('./Capture.svelte')} />
