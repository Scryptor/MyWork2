<script lang="ts">
	import RadioList from './RadioList.svelte';

	let { disabled = false }: { disabled?: boolean } = $props();
	const items = [
		{ id: 1, title: 'Центр' },
		{ id: 2, title: 'Север' }
	];
	let from = $state(1);
	let to = $state(2);
</script>

<RadioList label="Откуда" {items} key={(item) => item.id} bind:value={from} {disabled}>
	{#snippet row(item)}{item.title}{/snippet}
</RadioList>
<RadioList ariaLabel="Куда" {items} key={(item) => item.id} bind:value={to}>
	{#snippet row(item)}{item.title}{/snippet}
</RadioList>
<output>{from} → {to}</output>
