<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import Folder from '@lucide/svelte/icons/folder';
	import FolderOpen from '@lucide/svelte/icons/folder-open';
	import Check from '@lucide/svelte/icons/check';
	import { tick, untrack, type Snippet } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import type { StockCategory } from '$api/StockCategory';
	import { normalizeSearch } from '#lib/format/search.js';
	import { categoryBranch, categoryPath, categoryRows } from './categories.js';
	import { categoryText as t } from './category-text.js';

	let {
		categories,
		selected,
		query,
		exclude,
		showCounts = false,
		actions,
		onselect
	}: {
		categories: StockCategory[];
		selected: number | null;
		query: string;
		exclude?: number;
		showCounts?: boolean;
		actions?: Snippet<[StockCategory, boolean]>;
		onselect: (id: number) => void;
	} = $props();

	const expanded = new SvelteSet<number>();
	const search = $derived(normalizeSearch(query));
	const rows = $derived(categoryRows(categories, expanded, search, exclude));
	const current = $derived(categoryBranch(categories, selected));
	const branchKey = $derived(current.join('/'));
	let host: HTMLDivElement;
	// При обновлении счётчиков оставляем раскрытыми те же ветви. При переходе
	// по ссылке или переносе категории раскрываем новый путь целиком.
	function reveal() {
		for (const id of current) expanded.add(id);
		void tick().then(() =>
			host?.querySelector('[aria-pressed=true]')?.scrollIntoView?.({ block: 'nearest' })
		);
	}
	$effect(() => {
		if (branchKey) untrack(reveal);
	});

	function toggle(id: number) {
		if (!expanded.delete(id)) expanded.add(id);
	}
</script>

<div class="branches" bind:this={host}>
	{#if selected && current.length && !rows.some((r) => r.category.id === selected) && !search}
		<button type="button" class="path" onclick={reveal}>{categoryPath(categories, selected)}</button
		>
	{/if}
	{#each rows as row (row.category.id)}
		{@const c = row.category}
		{@const active = selected === c.id}
		<div class="branch" class:active class:nested={row.depth > 0} style:--depth={row.depth}>
			{#if row.hasChildren && !search}
				<button
					type="button"
					class="arrow"
					aria-expanded={row.expanded}
					aria-label={row.expanded ? t.fold(c.name) : t.expand(c.name)}
					onclick={() => toggle(c.id)}
				>
					{#if row.expanded}<ChevronDown size={14} aria-hidden="true" />{:else}<ChevronRight
							size={14}
							aria-hidden="true"
						/>{/if}
				</button>
			{:else}
				<span class="space" aria-hidden="true"></span>
			{/if}
			<button
				type="button"
				class="entry"
				aria-label={c.name}
				aria-pressed={active}
				title={c.name}
				onclick={() => onselect(c.id)}
			>
				{#if row.expanded}
					<FolderOpen size={16} aria-hidden="true" />
				{:else if row.depth < 2 || row.hasChildren}
					<Folder size={16} aria-hidden="true" />
				{:else}
					<span class="twig"></span>
				{/if}
				<span class="name">{c.name}</span>
				{#if showCounts}
					<span class="num">{c.positions}</span>
				{:else if active}
					<Check size={16} aria-hidden="true" />
				{/if}
			</button>
			{#if actions}
				<div class="actions">{@render actions(c, row.hasChildren)}</div>
			{/if}
		</div>
	{:else}
		{#if search || !exclude}<div class="empty">{search ? t.notFound : t.empty}</div>{/if}
	{/each}
</div>

<style>
	.branches {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-0-5);
	}
	.branch {
		position: relative;
		display: flex;
		align-items: center;
		margin-left: min(calc(var(--depth) * var(--space-4)), 35%);
		border-radius: var(--radius-sm);
		color: var(--text-2);
	}
	.nested::before {
		content: '';
		position: absolute;
		left: calc(-1 * var(--space-1));
		top: calc(-1 * var(--space-0-5));
		bottom: 0;
		border-left: 1px solid var(--border);
	}
	button {
		font: inherit;
		border: 0;
		background: transparent;
		cursor: pointer;
		color: inherit;
		padding: 0;
		text-align: left;
		border-radius: var(--radius-sm);
	}
	button:focus-visible {
		outline-offset: -2px;
	}
	.branch:hover,
	.arrow:hover {
		background: var(--surface-2);
	}
	.arrow,
	.space {
		width: var(--control-sm);
		flex: none;
		display: grid;
		place-items: center;
		min-height: max(var(--row-height), var(--control-md));
	}
	.entry {
		display: flex;
		align-items: center;
		align-self: stretch;
		min-width: 0;
		gap: var(--space-2);
		flex: 1;
		padding-right: var(--space-2);
	}
	.entry :global(svg) {
		flex: none;
	}
	.name {
		color: var(--text);
		flex: 1;
		min-width: 0;
		text-overflow: ellipsis;
		white-space: nowrap;
		overflow: hidden;
	}
	.num,
	.empty {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.empty {
		padding: var(--space-2);
	}
	.twig {
		width: var(--space-3);
		border-top: 1px solid var(--border-strong);
	}
	.actions {
		display: none;
		align-items: center;
	}
	.branch:is(.active, :hover, :focus-within) .actions,
	.actions:has(:global([aria-expanded='true'])) {
		display: flex;
	}
	.active,
	.path {
		background: var(--accent-soft);
		color: var(--accent-text);
		font-weight: 600;
		box-shadow: inset 3px 0 0 var(--accent);
	}
	.active .name,
	.active .num {
		color: inherit;
	}
	.path {
		padding: var(--space-2);
		overflow-wrap: anywhere;
	}
	:global([data-width='xs']) .branch {
		font-size: var(--text-lg);
	}
	@media (pointer: coarse) {
		.actions {
			display: flex;
		}
		.space {
			width: var(--space-3);
		}
		.entry {
			gap: var(--space-1);
		}
	}
</style>
