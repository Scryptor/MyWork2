<script lang="ts">
	import { tick, untrack } from 'svelte';
	import Boxes from '@lucide/svelte/icons/boxes';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import FolderInput from '@lucide/svelte/icons/folder-input';
	import FolderPlus from '@lucide/svelte/icons/folder-plus';
	import Inbox from '@lucide/svelte/icons/inbox';
	import PanelLeftClose from '@lucide/svelte/icons/panel-left-close';
	import Pencil from '@lucide/svelte/icons/pencil';
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import type { StockCategory } from '$api/StockCategory';
	import type { StockCategories } from '$api/StockCategories';
	import { errorReason } from '#lib/api/client.js';
	import { deleteStockCategory } from '#lib/api/stock.js';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import SlideOver from '#lib/ui/SlideOver.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { categoryPath } from './categories.js';
	import { categoryText as t } from './category-text.js';
	import StockCategoryBranches from './StockCategoryBranches.svelte';
	import StockCategoryDialog, { type CategoryEdit } from './StockCategoryDialog.svelte';

	let {
		data,
		selected,
		compact,
		canEdit,
		onselect,
		oncollapse,
		onchange,
		ondistribute
	}: {
		data: StockCategories;
		selected: number | null;
		compact: boolean;
		canEdit: boolean;
		onselect: (id: number | null) => void;
		oncollapse: () => void;
		onchange: () => void;
		ondistribute: () => void;
	} = $props();

	let searching = $state(false);
	let query = $state('');
	let field = $state<HTMLInputElement | null>(null);
	let edit = $state.raw<CategoryEdit | null>(null);
	let deleting = $state.raw<StockCategory | null>(null);
	let pending = $state<number | null>(null);

	async function toggleSearch() {
		searching = !searching;
		query = '';
		if (searching) {
			await tick();
			field?.focus();
		}
	}
	function select(id: number | null) {
		pending = null;
		searching = false;
		query = '';
		onselect(id);
		if (compact) oncollapse();
	}

	function saved(category: StockCategory) {
		if (edit?.mode === 'create') pending = category.id;
		edit = null;
		onchange();
	}
	// Выбор новой ветки ждёт обновления общего списка и счётчиков.
	$effect(() => {
		const id = pending;
		if (id !== null && data.categories.some((c) => c.id === id)) untrack(() => select(id));
	});

	function menu(c: StockCategory, hasChildren: boolean): MenuItem[] {
		const occupied = hasChildren || c.positions > 0;
		return [
			{
				label: t.addChild,
				icon: FolderPlus,
				onselect: () => (edit = { mode: 'create', parent: c.id })
			},
			{ label: t.rename, icon: Pencil, onselect: () => (edit = { mode: 'rename', category: c }) },
			{ label: t.move, icon: FolderInput, onselect: () => (edit = { mode: 'move', category: c }) },
			{ separator: true },
			{
				label: t.remove,
				icon: Trash2,
				danger: true,
				onselect: () => {
					if (occupied) toast.show({ message: t.cannotRemove });
					else deleting = c;
				}
			}
		];
	}

	async function remove() {
		const target = deleting;
		if (!target || !canEdit) return;
		try {
			await deleteStockCategory(target.id, target.version);
			if (selected === target.id) select(target.parent_id);
		} catch (e) {
			toast.show({ message: errorReason(e), tone: 'danger' });
		}
		onchange();
	}
</script>

{#snippet controls()}
	<IconButton label={t.search} icon={Search} pressed={searching} onclick={toggleSearch} />
	{#if canEdit}
		<IconButton
			label={t.add}
			icon={Plus}
			onclick={() => (edit = { mode: 'create', parent: null })}
		/>
	{/if}
{/snippet}

{#snippet actions(category: StockCategory, hasChildren: boolean)}
	<DropdownMenu items={menu(category, hasChildren)} label={t.actions(category.name)}>
		{#snippet trigger(props)}
			<IconButton {...props} icon={Ellipsis} size="sm" label={t.actions(category.name)} />
		{/snippet}
	</DropdownMenu>
{/snippet}

{#snippet list()}
	{#if searching}
		<div class="search">
			<TextInput
				type="search"
				ariaLabel={t.search}
				placeholder={t.search}
				autocomplete="off"
				bind:ref={field}
				bind:value={query}
			>
				{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
			</TextInput>
		</div>
	{/if}
	<div class="nodes">
		<button
			type="button"
			class="line"
			aria-pressed={selected === null}
			aria-label={t.all}
			onclick={() => select(null)}
		>
			<Boxes size={16} aria-hidden="true" />{t.all}<span class="num">{data.total}</span>
		</button>
		<div class="divider"></div>
		<StockCategoryBranches
			categories={data.categories}
			{selected}
			{query}
			showCounts
			actions={canEdit ? actions : undefined}
			onselect={select}
		/>
	</div>
{/snippet}
{#snippet bottom()}
	<div class="bottom">
		<button
			type="button"
			class="line"
			aria-label={t.none}
			aria-pressed={selected === 0}
			onclick={() => select(0)}
		>
			<Inbox size={16} aria-hidden="true" />{t.none}<span class="num">{data.uncategorized}</span>
		</button>
		{#if canEdit}
			<div class="distribute">
				<Button size="sm" variant="ghost" icon={FolderInput} onclick={ondistribute}
					>{t.distribute}</Button
				>
			</div>
		{/if}
	</div>
{/snippet}

{#if compact}
	<SlideOver open title={t.title} actions={controls} footer={bottom} onclose={oncollapse}>
		{@render list()}
	</SlideOver>
{:else}
	<aside aria-label={t.title}>
		<header>
			<strong>{t.title}</strong>
			{@render controls()}
			<IconButton icon={PanelLeftClose} label={t.collapse} onclick={oncollapse} />
		</header>
		{@render list()}
		{@render bottom()}
	</aside>
{/if}
{#if canEdit && edit}
	<StockCategoryDialog
		{edit}
		categories={data.categories}
		onsaved={saved}
		onclose={() => (edit = null)}
	/>
{/if}
{#if canEdit && deleting}
	<ConfirmDialog
		bind:open={
			() => deleting !== null,
			(v) => {
				if (!v) deleting = null;
			}
		}
		title={t.deleteTitle}
		description={t.deletePrompt(categoryPath(data.categories, deleting.id))}
		confirmLabel={t.remove}
		onconfirm={remove}
	/>
{/if}

<style>
	aside {
		display: flex;
		flex-direction: column;
		flex: 0 0 clamp(14rem, 16.7vw, 16rem);
		min-height: 0;
		min-width: 0;
		box-sizing: border-box;
		overflow: hidden;
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
	}
	header {
		display: flex;
		align-items: center;
		padding: var(--space-1-5) var(--space-2) var(--space-1-5) var(--space-3);
		border-bottom: 1px solid var(--border);
	}
	strong {
		font-weight: 600;
		margin-right: auto;
	}
	.search {
		padding-bottom: var(--space-2);
	}
	aside .search {
		padding: var(--space-2) var(--space-2) 0;
	}
	aside .nodes {
		padding: var(--space-2);
		flex: 1;
		overflow: auto;
		min-height: 0;
	}
	.line {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		border: none;
		width: 100%;
		min-height: max(var(--row-height), var(--control-md));
		font: inherit;
		text-align: left;
		color: var(--text);
		background: transparent;
		cursor: pointer;
		border-radius: var(--radius-sm);
		padding: 0 var(--space-2);
	}
	.line:hover {
		background: var(--surface-2);
	}
	.line .num {
		margin-left: auto;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.line[aria-pressed='true'] {
		color: var(--accent-text);
		background: var(--accent-soft);
		font-weight: 600;
		box-shadow: inset 3px 0 0 var(--accent);
	}
	.line[aria-pressed='true'] .num {
		color: inherit;
	}
	.divider {
		border-bottom: 1px solid var(--border);
		margin: var(--space-1-5) var(--space-1);
	}
	.bottom {
		box-sizing: border-box;
		width: 100%;
		min-width: 0;
	}
	aside .bottom {
		border-top: 1px solid var(--border);
		padding: var(--space-1) var(--space-2);
	}
	.distribute {
		display: flex;
		align-items: center;
		border-top: 1px solid var(--border);
		padding: var(--space-1-5) var(--space-2);
		margin: var(--space-1) calc(-1 * var(--space-2)) 0;
	}
	.distribute :global(.btn) {
		max-width: 100%;
		color: var(--accent-text);
		min-height: var(--control-md);
	}
	:global([data-width='xs']) .line {
		font-size: var(--text-lg);
	}
</style>
