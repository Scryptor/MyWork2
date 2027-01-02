<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import { matchesQuery } from '#lib/format/search.js';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { command, fields } from './catalog.js';
	import { templateOptions } from './editor.js';
	import { textEntry } from './templates.js';
	import type { MenuEntry, MenuSection } from './types.js';

	type Palette = 'commands' | 'templates' | 'fields';
	let {
		palette = $bindable(),
		section,
		labels,
		expanded,
		onadd,
		oninsert
	}: {
		palette: Palette;
		section: MenuSection;
		labels: Record<string, string>;
		expanded: boolean;
		onadd: (item: MenuEntry) => void;
		oninsert?: (key: string) => void;
	} = $props();

	const searchLabels = {
		commands: 'Поиск команд',
		templates: 'Поиск шаблонов',
		fields: 'Поиск полей'
	};
	const templates = $derived(templateOptions(section));
	const options = $derived([
		{ value: 'commands', label: 'Команды' },
		{ value: 'fields', label: 'Поля' },
		...(templates.length ? [{ value: 'templates', label: 'Шаблоны' }] : [])
	] as { value: Palette; label: string }[]);
	let query = $derived.by(() => {
		void palette;
		return '';
	});
	const catalog = $derived.by(() => {
		if (palette === 'templates')
			return templates.map((entry) => ({ id: entry.template, label: entry.label, entry }));
		if (palette === 'fields')
			return Object.entries(fields[section]).map(([id, label]) => ({
				id,
				label,
				entry: textEntry(label, '{' + id + '}')
			}));
		return Object.entries(labels).map(([id, label]) => ({
			id,
			label,
			entry: id.startsWith('status:')
				? ({ kind: 'command', action: id, icon: 'status' } as MenuEntry)
				: command(id)
		}));
	});
	const choices = $derived(
		catalog.filter(({ id, label }) => matchesQuery(label + ' ' + id, query))
	);
	const insert = $derived(palette === 'fields' ? oninsert : undefined);
</script>

<div class="picker">
	<SegmentedControl
		label="Добавить в меню"
		{options}
		bind:value={
			() => palette,
			(value) => {
				if (value) palette = value;
			}
		}
	/>
	{#if insert}
		<p>Нажмите на поле для вставки в текст или на плюс для отдельного пункта.</p>
	{/if}
	<TextInput
		type="search"
		ariaLabel={searchLabels[palette]}
		placeholder={searchLabels[palette]}
		bind:value={query}
	>
		{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
	</TextInput>
	<div class="choices" class:expanded class:compact={!!insert}>
		{#each choices as choice (choice.id)}
			{@const addLabel = 'Добавить пункт «' + choice.label + '»'}
			{@const add = () => onadd(structuredClone(choice.entry))}
			<div class="choice">
				<button
					type="button"
					class="main"
					aria-label={insert ? 'Вставить «' + choice.label + '»' : addLabel}
					onclick={() => (insert ? insert(choice.id) : add())}
				>
					<span>{choice.label}</span>
					{#if !insert}<Plus size={14} aria-hidden="true" />{/if}
				</button>
				{#if insert}
					<button type="button" class="plus" aria-label={addLabel} title={addLabel} onclick={add}>
						<Plus size={16} aria-hidden="true" />
					</button>
				{/if}
			</div>
		{:else}
			<p>Ничего не найдено</p>
		{/each}
	</div>
</div>

<style>
	.picker {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		padding: var(--space-3);
	}
	.picker :global(.seg) {
		justify-self: start;
	}
	p {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.choices {
		max-height: 15rem;
		overflow: auto;
	}
	.choices.expanded {
		max-height: max(14rem, calc(100dvh - var(--topbar-height) - 19rem));
	}
	.choices.compact {
		max-height: 9rem;
	}
	.choice {
		display: flex;
		align-items: center;
	}
	button {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: var(--space-1) var(--space-2);
		gap: var(--space-2);
		min-height: var(--control-md);
		background: transparent;
		border: none;
		border-radius: var(--radius-sm);
		cursor: pointer;
		font: inherit;
		text-align: left;
		color: var(--text);
	}
	button:hover {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	button:focus-visible {
		outline-offset: -2px;
	}
	button :global(svg) {
		flex: none;
		color: var(--accent-text);
	}
	.main {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
	}
</style>
