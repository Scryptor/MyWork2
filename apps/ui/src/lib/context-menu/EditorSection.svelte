<script lang="ts">
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import FolderPlus from '@lucide/svelte/icons/folder-plus';
	import Minus from '@lucide/svelte/icons/minus';
	import Plus from '@lucide/svelte/icons/plus';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import { tick } from 'svelte';
	import type { Status } from '$api/Status';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Kbd from '#lib/ui/Kbd.svelte';
	import Select from '#lib/ui/Select.svelte';
	import SortableList from '#lib/ui/SortableList.svelte';
	import { menuIcons } from './icons.js';
	import { destinations, editorActions, entryName, menuLevels } from './editor.js';
	import { exampleText } from './editor-example.js';
	import { MAX_MENU_DEPTH, type MenuEntry, type MenuSection } from './model.js';
	import { textEntry } from './templates.js';
	import EditorProperties from './EditorProperties.svelte';
	import EditorPicker from './EditorPicker.svelte';

	let {
		section,
		statuses,
		items = $bindable(),
		selected = $bindable()
	}: {
		section: MenuSection;
		statuses: Status[];
		items: MenuEntry[];
		selected?: MenuEntry;
	} = $props();
	const labels = $derived(editorActions(section, statuses));
	let palette = $state<'commands' | 'templates' | 'fields'>('commands');
	let list: HTMLElement;
	let properties = $state<ReturnType<typeof EditorProperties>>();
	const levels = $derived(menuLevels(items));
	const current = $derived(
		levels.find(({ items }) => selected && items.includes(selected)) ?? levels[0]!
	);
	const index = $derived(selected ? current.items.indexOf(selected) : -1);
	const choices = $derived(selected ? destinations(levels, selected) : []);
	const depth = $derived(current.path.length + (selected?.kind === 'group' ? 1 : 0));

	// SortableList требует постоянный числовой ключ. В документ меню он не попадает.
	const ids = new WeakMap<MenuEntry, number>();
	let nextId = 0;
	function key(item: MenuEntry) {
		if (!ids.has(item)) ids.set(item, ++nextId);
		return ids.get(item)!;
	}
	function label(item: MenuEntry) {
		return entryName(item, labels);
	}
	function reorder(rows: MenuEntry[], order: number[]) {
		const byId = new Map(rows.map((row) => [key(row), row]));
		if (order.length !== rows.length || order.some((id) => !byId.has(id))) return;
		rows.splice(0, rows.length, ...order.map((id) => byId.get(id)!));
	}
	function select(item: MenuEntry) {
		selected = item === selected ? undefined : item;
		if (selected?.kind === 'text') palette = 'fields';
	}
	async function reveal() {
		await tick();
		list?.querySelector<HTMLElement>('[aria-pressed=true]')?.scrollIntoView({ block: 'nearest' });
	}

	function add(item: MenuEntry, edit = false) {
		if (item.kind === 'group' && depth >= MAX_MENU_DEPTH) return;
		const inside = selected?.kind === 'group';
		const rows = selected?.kind === 'group' ? selected.children : current.items;
		const at = inside || index < 0 ? rows.length : index + 1;
		rows.splice(at, 0, item);
		selected = rows[at];
		if (item.kind === 'text') palette = 'fields';
		void reveal();
		if (edit) void tick().then(() => properties?.focusTitle());
	}
	function remove() {
		if (index < 0) return;
		const { items: rows, path } = current;
		const at = index;
		rows.splice(at, 1);
		selected = rows[at] ?? rows[at - 1] ?? path.at(-1);
	}
	function move(step: number) {
		const at = index;
		const rows = current.items;
		if (!selected || at < 0 || at + step < 0 || at + step >= rows.length) return;
		rows.splice(at, 1);
		rows.splice(at + step, 0, selected);
		void reveal();
	}
	function relocate(value: number | null) {
		const target = choices.find((choice) => choice.value === value)?.items;
		if (!selected || !target || target === current.items || index < 0) return;
		current.items.splice(index, 1);
		target.push(selected);
		void reveal();
	}
</script>

{#snippet tree(rows: MenuEntry[])}
	<SortableList items={rows} {key} {label} onreorder={(order) => reorder(rows, order)}>
		{#snippet row(item)}
			{@const active = selected === item}
			{@const open = item.kind === 'group' && (active || current.path.includes(item))}
			{@const Icon =
				item.kind !== 'separator' &&
				menuIcons[item.icon ?? (item.kind === 'text' ? 'copy' : 'none')]}
			<button
				class="entry"
				type="button"
				aria-pressed={active}
				aria-label={label(item)}
				aria-expanded={item.kind === 'group' ? open : undefined}
				onclick={() => select(item)}
			>
				{#if item.kind === 'separator'}
					<span class="line"></span>
				{:else}
					{#if Icon}<Icon size={16} aria-hidden="true" />{/if}
					<span class="name">{label(item)}</span>
					{#if item.kind === 'group'}<ChevronRight
							class={open ? 'down' : ''}
							size={16}
							aria-hidden="true"
						/>
					{:else if item.shortcut}<Kbd shortcut={item.shortcut} hint={false} />{/if}
				{/if}
			</button>
			{#if open && item.kind === 'group'}
				{#if item.children.length}
					{@render tree(item.children)}
				{:else}
					<p>Добавьте первый пункт подменю</p>
				{/if}
			{/if}
		{/snippet}
	</SortableList>
{/snippet}

<div class="editor">
	<section class="tree">
		<div class="row">
			<h2>Пункты меню</h2>
			<IconButton label="Выше" icon={ArrowUp} disabled={index <= 0} onclick={() => move(-1)} />
			<IconButton
				label="Ниже"
				icon={ArrowDown}
				disabled={index < 0 || index >= current.items.length - 1}
				onclick={() => move(1)}
			/>
			<IconButton label="Удалить пункт" icon={Trash2} disabled={!selected} onclick={remove} />
		</div>
		<div class="menu" bind:this={list}>
			{#if items.length}
				{@render tree(items)}
			{:else}
				<p>Меню пусто. Добавьте команду, поле или шаблон.</p>
			{/if}
		</div>
	</section>
	<section class="inspector">
		<div class="row">
			<Button size="sm" icon={Plus} onclick={() => add(textEntry('Новый шаблон', ''), true)}
				>Новый шаблон</Button
			>
			<Button
				size="sm"
				icon={FolderPlus}
				disabled={depth >= MAX_MENU_DEPTH}
				onclick={() => add({ kind: 'group', label: 'Новое подменю', children: [] }, true)}
				>Подменю</Button
			>
			<Button size="sm" icon={Minus} onclick={() => add({ kind: 'separator' })}>Разделитель</Button>
		</div>
		{#if selected}
			{#key selected}
				<EditorProperties bind:this={properties} bind:entry={selected} {items} {section} {labels}>
					{#if choices.length > 1}
						<Select
							label="Расположение"
							items={choices}
							bind:value={
								() => choices.find((item) => item.items === current.items)?.value ?? null, relocate
							}
						/>
					{/if}
				</EditorProperties>
			{/key}
		{/if}
		<EditorPicker
			{section}
			{labels}
			bind:palette
			expanded={!selected}
			onadd={add}
			oninsert={selected?.kind === 'text' ? (key) => properties?.insert(key) : undefined}
		/>
		{#if selected?.kind === 'text' && selected.template.trim()}
			<div class="example">
				<span>Пример на вымышленных данных</span>
				<div role="region" aria-label="Пример сообщения">{exampleText(section, selected)}</div>
			</div>
		{/if}
	</section>
</div>

<style>
	.editor {
		display: grid;
		grid-template-columns: minmax(0, 4fr) minmax(0, 6fr);
		align-items: start;
		gap: var(--space-3);
	}
	section {
		min-width: 0;
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
	}
	.tree {
		position: sticky;
		top: calc(var(--space-12) + var(--space-3));
	}
	.example {
		margin: 0 var(--space-3) var(--space-3);
		padding: var(--space-2) var(--space-3);
		border-left: 3px solid var(--accent);
		border-radius: var(--radius-sm);
		background: var(--surface-2);
	}
	.example span {
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	.example div {
		margin-top: var(--space-1);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		max-height: 12rem;
		overflow: auto;
	}
	.menu {
		padding: var(--space-1);
		max-height: max(14rem, calc(100dvh - var(--topbar-height) - 13rem));
		overflow: auto;
	}
	.menu :global(ul) {
		gap: 0;
	}
	.menu :global(li) {
		align-items: flex-start;
		padding: var(--space-0-5);
		gap: var(--space-0-5);
		border: none;
	}
	.menu :global(button[data-handle]) {
		margin-top: calc((var(--control-md) - var(--control-sm)) / 2);
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		padding: var(--space-2) var(--space-3);
		flex-wrap: wrap;
		border-bottom: 1px solid var(--border);
		min-height: var(--control-md);
	}
	h2 {
		flex: 1;
		margin: 0;
		font-size: var(--text-lg);
		font-weight: 600;
	}
	.entry {
		width: 100%;
		min-height: var(--control-md);
		display: flex;
		align-items: center;
		text-align: left;
		gap: var(--space-2);
		background: transparent;
		color: var(--text);
		font: inherit;
		border: 0;
		border-radius: var(--radius-sm);
		padding: var(--space-1) var(--space-2);
		cursor: pointer;
	}
	.entry:hover {
		background: var(--surface-3);
	}
	.entry[aria-pressed='true'] {
		background: var(--accent-soft);
		color: var(--accent-text);
		font-weight: 600;
	}
	.entry :global(svg) {
		flex: none;
	}
	.entry :global(.down) {
		transform: rotate(90deg);
	}
	.line {
		height: 1px;
		flex: 1;
		background: var(--border-strong);
	}
	.entry[aria-pressed='true'] .line {
		background: var(--accent);
	}
	.name {
		flex: 1;
		overflow-wrap: anywhere;
		min-width: 0;
	}
	p {
		margin: var(--space-2);
		color: var(--text-3);
	}
	:global([data-width='xs']) .editor {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='xs']) .tree {
		position: static;
	}
	:global([data-width='xs']) .menu {
		max-height: 30dvh;
	}
</style>
