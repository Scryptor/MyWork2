<script lang="ts" generics="T">
	import type { Snippet, Component } from 'svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Slice from './Slice.svelte';

	let {
		title,
		icon,
		rows,
		search,
		children
	}: {
		title: string;
		icon: Component;
		rows: T[];
		search?: (row: T) => string;
		children: Snippet<[T, number]>;
	} = $props();
	let expanded = $state(false);
</script>

{#if rows.length}
	<Disclosure {title} {icon} bind:expanded inset meta={String(rows.length)}>
		{#if expanded}
			<Slice {rows} {search} {children} />
		{/if}
	</Disclosure>
{/if}
