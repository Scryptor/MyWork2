<script lang="ts">
	import { onMount } from 'svelte';
	import { inbox, startInbox } from './inbox.svelte.js';
	import InboxList from './InboxList.svelte';
	import Review from './Review.svelte';

	let { canMove }: { canMove: boolean } = $props();
	onMount(startInbox);
	const current = $derived(inbox.view);
</script>

{#if current}
	{#key current}
		{#if current.reportId !== null}
			<Review id={current.reportId} orderId={current.orderId} pending={current.pending} {canMove} />
		{:else}
			<InboxList orderId={current.orderId} />
		{/if}
	{/key}
{/if}
