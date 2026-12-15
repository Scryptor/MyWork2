<script lang="ts">
	import type { ChecklistItem } from '$api/ChecklistItem';
	import Check from '@lucide/svelte/icons/check';
	import MapPin from '@lucide/svelte/icons/map-pin';
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { newDraftKey } from '#lib/intake/draft.js';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import {
		existingCheck,
		groupName,
		portGroup,
		searchCatalog,
		type CatalogFilter
	} from './catalog.js';
	import CheckIcon from './CheckIcon.svelte';
	import { isPort } from './positions.js';

	let {
		items,
		disabled = false,
		group,
		query = $bindable(''),
		filter = $bindable('all'),
		onadd,
		onposition
	}: {
		items: ChecklistItem[];
		disabled?: boolean;
		group?: string;
		query?: string;
		filter?: CatalogFilter;
		onadd: (item: ChecklistItem) => void;
		onposition?: (item: ChecklistItem) => void;
	} = $props();

	const visible = $derived.by(() => {
		const found = searchCatalog(query, group === portGroup ? 'ports' : filter);
		if (group) found.sort((a, b) => Number(b.group === group) - Number(a.group === group));
		return found.map((item) => {
			const added = existingCheck(items, item);
			const position = !!onposition && added && isPort(added);
			const action = position
				? 'Расположение — '
				: added
					? group
						? 'В чек-листе · '
						: 'В шаблоне · '
					: 'Добавить ';
			return { item, added, position, action };
		});
	});

	function select({ item, added, position }: (typeof visible)[number]) {
		if (disabled) return;
		if (position && added) onposition?.(added);
		else if (!added) {
			// Прежний пункт могли переименовать. Его ключ по-прежнему связан с его ответом.
			const key = items.some((entry) => entry.key === item.key) ? newDraftKey() : item.key;
			onadd({ ...item, key, group: groupName(items, item.group) });
		}
	}

	// В отдельном окне сочетание действует только на результат поиска, не на весь чек-лист.
	$effect(() => {
		if (group)
			return submitShortcut(() => {
				if (visible.length === 1) select(visible[0]!);
			});
	});
</script>

<div class="filters">
	<TextInput
		ariaLabel="Найти проверку"
		type="search"
		maxlength={group ? 40 : undefined}
		placeholder={group === portGroup ? 'Например, HDMI' : 'Например, Wi-Fi или HDMI'}
		bind:value={query}
	>
		{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
	</TextInput>
	{#if group !== portGroup}<SegmentedControl
			label="Показать"
			size="sm"
			bind:value={filter}
			options={[
				{ value: 'all', label: 'Все' },
				{ value: 'functions', label: 'Функции' },
				{ value: 'ports', label: 'Разъёмы' }
			]}
		/>{/if}
</div>

{#key query + filter}
	<div class="scroll">
		{#each visible as entry, i (entry.item.key)}
			{@const { item, added, position, action } = entry}
			{#if visible[0]?.item.group !== visible.at(-1)?.item.group && visible[i - 1]?.item.group !== item.group}
				<h4>{item.group}</h4>
			{/if}
			<button
				type="button"
				class="choice"
				class:added={!!added}
				aria-label={action + item.label}
				disabled={disabled || (!!added && !position)}
				onclick={() => select(entry)}
			>
				<CheckIcon icon={item.icon} />
				<span>{item.label}</span>
				{#if position}
					<small>Количество и сторона</small>
					<MapPin size={16} aria-hidden="true" />
				{:else if added}<Check size={16} aria-hidden="true" />{:else}<Plus
						size={16}
						aria-hidden="true"
					/>{/if}
			</button>
		{:else}
			<div class="empty">
				<strong>Подходящих пунктов нет</strong>
				<span>Попробуйте другое название или добавьте свой пункт.</span>
			</div>
		{/each}
	</div>
{/key}

<style>
	.filters {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.filters :global(.field) {
		flex: 1 1 13rem;
	}
	.scroll {
		overflow-y: auto;
		overscroll-behavior: contain;
		flex: 1;
		padding: var(--space-1);
		margin-inline: calc(-1 * var(--space-1));
	}
	h4 {
		margin: 0;
		font-weight: 600;
		color: var(--text-3);
		font-size: var(--text-sm);
		padding: var(--space-2) var(--space-1);
		border-bottom: 1px solid var(--border);
	}
	h4:first-child {
		padding-top: 0;
	}
	button {
		display: flex;
		align-items: center;
		text-align: left;
		min-width: 0;
		gap: var(--space-2);
		border: 0;
		border-radius: var(--radius-sm);
		padding: var(--space-1);
		color: var(--text-2);
		font: inherit;
		background: transparent;
		cursor: pointer;
		min-height: var(--control-lg);
	}
	button:disabled {
		cursor: default;
	}
	button :global(svg) {
		flex: none;
	}
	button span {
		color: var(--text);
		overflow-wrap: anywhere;
	}
	button:hover:not(:disabled) {
		background: var(--surface-3);
	}
	.choice {
		width: 100%;
	}
	.choice span {
		flex: 1;
	}
	.choice.added {
		color: var(--accent-text);
	}
	.choice.added span {
		color: inherit;
	}
	.choice:disabled:not(.added) {
		opacity: 0.6;
	}
	.empty {
		display: grid;
		align-content: center;
		justify-items: center;
		gap: var(--space-2);
		padding-inline: var(--space-5);
		color: var(--text-3);
		text-align: center;
		height: 100%;
	}
	.empty strong {
		color: var(--text);
		font-size: var(--text-lg);
		font-weight: 500;
	}

	small {
		font-size: var(--text-xs);
		max-width: 40%;
		text-align: right;
	}
</style>
