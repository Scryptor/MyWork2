<script lang="ts">
	import { pageUrls, freeUrls } from '#lib/print/pages.js';
	let { png, alt }: { png: string; alt: string } = $props();
	let url = $state('');
	$effect(() => {
		const urls = pageUrls([png]);
		url = urls[0]!;
		return () => freeUrls(urls);
	});
</script>

{#if url}<img src={url} {alt} draggable="false" />{/if}

<style>
	img {
		display: block;
		inline-size: 100%;
		block-size: 100%;
		object-fit: contain;
		user-select: none;
		pointer-events: none;
	}
</style>
