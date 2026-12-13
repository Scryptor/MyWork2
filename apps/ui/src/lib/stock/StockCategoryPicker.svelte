<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Folder from '@lucide/svelte/icons/folder';
	import Search from '@lucide/svelte/icons/search';
	import Check from '@lucide/svelte/icons/check';
	import type { StockCategory } from '$api/StockCategory';
	import Field from '#lib/ui/Field.svelte';
	import Popover from '#lib/ui/Popover.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import StockCategoryBranches from './StockCategoryBranches.svelte';
	import { categoryPath } from './categories.js';
	import { categoryText as t } from './category-text.js';

	let {
		categories,
		value = $bindable(null),
		id,
		readonly = false,
		error,
		onchange,
		parent = false,
		suggested = false,
		exclude
	}: {
		categories: StockCategory[];
		value: number | null;
		id?: string;
		readonly?: boolean;
		error?: string;
		onchange?: (id: number | null) => void;
		parent?: boolean;
		suggested?: boolean;
		exclude?: number;
	} = $props();
	const uid = $props.id();
	const label = $derived(parent ? t.parent : t.field);
	const empty = $derived(parent ? t.root : suggested ? t.suggested : t.none);
	const path = $derived(value === null ? empty : categoryPath(categories, value));
	let open = $state(false);
	let query = $state('');
	function show(next: boolean) {
		if (next) query = '';
		open = next;
	}
	function choose(next: number | null) {
		open = false;
		if (value === next && !suggested) return;
		value = next;
		onchange?.(next);
	}
</script>

<Field id={id ?? uid} {label} {error}>
	{#snippet children(f)}
		<Popover
			bind:open={() => open, show}
			label={parent ? t.pickParent : t.choose}
			width="max(16rem, var(--bits-popover-anchor-width, 22rem))"
		>
			{#snippet trigger(props)}
				<button
					{...props}
					type="button"
					id={f.id}
					class="mw-box select"
					class:invalid={f.invalid}
					title={path}
					aria-label={label}
					aria-describedby={f.describedBy}
					disabled={readonly}
				>
					<Folder size={16} aria-hidden="true" />
					<span class="path">{path}</span>
					{#if !readonly}<ChevronDown size={16} aria-hidden="true" />{/if}
				</button>
			{/snippet}
			<div class="options">
				<TextInput
					type="search"
					ariaLabel={t.search}
					placeholder={t.search}
					autocomplete="off"
					bind:value={query}
				>
					{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
				</TextInput>
				<div class="scroll">
					<StockCategoryBranches
						{categories}
						{query}
						{exclude}
						selected={value}
						onselect={choose}
					/>
				</div>
				<button
					type="button"
					class="empty"
					aria-pressed={value === null}
					onclick={() => choose(null)}
				>
					{empty}
					{#if value === null}<Check size={16} aria-hidden="true" />{/if}
				</button>
			</div>
		</Popover>
	{/snippet}
</Field>

<style>
	.select {
		cursor: pointer;
		text-align: left;
		color: var(--text-3);
	}
	.select:disabled {
		cursor: default;
	}
	.path {
		flex: 1;
		min-width: 0;
		color: var(--text);
		text-overflow: ellipsis;
		overflow: hidden;
		white-space: nowrap;
	}
	.select :global(svg) {
		flex: none;
	}
	.select :global(svg:first-child) {
		color: var(--accent-text);
	}
	.options {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		max-height: calc(var(--bits-popover-content-available-height, 100dvh) - var(--space-8));
	}
	.scroll {
		overflow: auto;
		min-height: 0;
		max-height: var(--popup-max-height);
	}
	.empty {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--control-md);
		padding: 0 var(--space-2);
		border: none;
		border-top: 1px solid var(--border);
		color: var(--text-2);
		background: none;
		cursor: pointer;
		font: inherit;
	}
	.empty:hover {
		background: var(--surface-2);
	}
	.empty[aria-pressed='true'] {
		color: var(--accent-text);
		font-weight: 600;
	}
</style>
