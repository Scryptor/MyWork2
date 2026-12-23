<script lang="ts" generics="T">
	import type { Snippet } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import { matchesQuery } from '#lib/format/search.js';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Button from '#lib/ui/Button.svelte';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';

	// Готовые строки одного снимка уже в памяти. В DOM нужна только открытая часть.
	let {
		rows,
		search,
		children,
		size = 30
	}: {
		rows: T[];
		search?: (row: T) => string;
		children: Snippet<[T, number]>;
		size?: number;
	} = $props();
	let query = $state('');
	let first = $state(0);
	const filtered = $derived.by(() => {
		const text = search;
		if (!text || !query.trim()) return rows;
		return rows.filter((r) => matchesQuery(text(r), query));
	});
	const start = $derived(first >= filtered.length ? 0 : first);
	const end = $derived(Math.min(start + size, filtered.length));
</script>

{#if search && rows.length > size}
	<TextInput
		type="search"
		bind:value={query}
		oninput={() => (first = 0)}
		label="Поиск по разделу"
		size="sm"
	/>
{/if}
{#if !filtered.length}
	<span>{ru.common.nothingFound}</span>
{:else}
	{#if filtered.length > size}
		<div class="pager">
			<Button
				size="sm"
				icon={ChevronLeft}
				aria-label={ru.pcDiagnostics.previousPage}
				disabled={!start}
				onclick={() => (first = Math.max(0, start - size))}
			/>
			<span class="num" aria-live="polite">{start + 1}–{end} из {filtered.length}</span>
			<Button
				size="sm"
				icon={ChevronRight}
				aria-label={ru.pcDiagnostics.nextPage}
				disabled={end === filtered.length}
				onclick={() => (first = start + size)}
			/>
		</div>
	{/if}
	<ul>
		{#each filtered.slice(start, end) as row, i (row)}
			<li>{@render children(row, start + i)}</li>
		{/each}
	</ul>
{/if}

<style>
	ul {
		padding: 0;
		margin: 0;
		list-style: none;
		min-width: 0;
	}
	li {
		padding-block: var(--space-2);
		overflow-wrap: anywhere;
		min-width: 0;
	}
	li + li {
		border-top: 1px solid var(--border);
	}
	.pager {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
</style>
