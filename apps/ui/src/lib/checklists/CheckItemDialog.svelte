<script lang="ts">
	import { untrack } from 'svelte';
	import MapPin from '@lucide/svelte/icons/map-pin';
	import type { ChecklistItem } from '$api/ChecklistItem';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { catalog, groupName } from './catalog.js';
	import CheckIcon from './CheckIcon.svelte';
	import CheckIconPalette, { iconLabel } from './CheckIconPalette.svelte';
	import { duplicateCheck, hasPosition, portName, isPort, positionError } from './positions.js';

	let {
		item,
		items,
		onclose,
		onsave
	}: {
		item: ChecklistItem;
		items: ChecklistItem[];
		onclose: () => void;
		onsave: (item: ChecklistItem) => void;
	} = $props();

	const base = untrack(() => portName(item));
	let label = $state(base);
	let group = $state(untrack(() => item.group));
	let icon = $state(untrack(() => item.icon));
	const editing = $derived(items.some((entry) => entry.key === item.key));
	const groups = $derived(
		Array.from(new Set([...items, ...catalog].map((entry) => entry.group)), (value) => ({ value }))
	);
	let choosing = $state(false);
	const port = $derived(isPort({ ...item, icon }));
	const placed = $derived(editing && hasPosition(item));
	const suffix = $derived(port ? item.label.slice(base.length) : '');
	const candidate = $derived({
		key: item.key,
		label: label.trim() + suffix,
		group: group.trim(),
		icon,
		...(editing && port && item.position ? { position: item.position } : {})
	});
	const duplicate = $derived(
		items.some((other) => other.key !== item.key && duplicateCheck(other, candidate))
	);
	const valid = $derived(
		label.trim() &&
			Array.from(candidate.label).length <= 40 &&
			group.trim() &&
			group.trim().length <= 32 &&
			!duplicate
	);
	// Ctrl+Enter в поле названия проходит через onenter и через сочетание всего окна.
	let submitted = false;
	function apply() {
		if (choosing || submitted || !valid) return;
		submitted = true;
		onsave({
			...candidate,
			group: groupName(
				items.filter((entry) => entry.key !== item.key),
				candidate.group
			)
		});
	}
	$effect(() => submitShortcut(apply));
</script>

<Dialog open title={editing ? 'Изменить пункт' : 'Новый пункт'} {onclose}>
	<div class="fields">
		<TextInput
			label="Название пункта"
			maxlength={40 - suffix.length}
			bind:value={label}
			placeholder="Например, USB-C справа"
			error={duplicate
				? 'В разделе уже есть такой пункт'
				: positionError([candidate], []) || undefined}
			hint={suffix ? 'В чек-листе — ' + candidate.label : undefined}
			onenter={apply}
		/>
		<Combobox
			label="Раздел"
			placeholder="Выберите или введите свой"
			items={groups}
			bind:value={group}
			error={group.trim().length > 32 ? 'До 32 символов' : undefined}
		/>
		<div class="preview">
			<div class="sample"><CheckIcon {icon} /></div>
			<div class="caption">
				<span>Значок пункта</span>
				<strong aria-live="polite">{iconLabel(icon)}</strong>
			</div>
			<Button aria-haspopup="dialog" onclick={() => (choosing = true)}>Изменить</Button>
			{#if port || placed}
				<div class="hint" class:warning={!port} role="status">
					<MapPin size={14} aria-hidden="true" />
					{#if !port}
						После сохранения разъём исчезнет со схемы устройства.
					{:else if placed}
						Расположение разъёма на схеме сохранится.
					{:else}
						Разъём можно разместить на схеме устройства.
					{/if}
				</div>
			{/if}
		</div>
	</div>
	{#snippet footer()}
		<Button onclick={onclose}>{ru.common.cancel}</Button>
		<Button variant="primary" onclick={apply} disabled={!valid}
			>{editing ? 'Готово' : 'Добавить'}</Button
		>
	{/snippet}
</Dialog>

{#if choosing}
	<CheckIconPalette
		{icon}
		onselect={(value) => {
			icon = value;
			choosing = false;
		}}
		onclose={() => (choosing = false)}
	/>
{/if}

<style>
	.fields {
		display: grid;
		gap: var(--space-3);
	}
	.preview {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
	}
	.sample {
		display: grid;
		place-items: center;
		width: var(--space-10);
		height: var(--space-10);
		border-radius: var(--radius-md);
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.caption {
		display: grid;
		overflow-wrap: anywhere;
	}
	.caption span,
	.hint {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.caption strong {
		font-weight: 600;
	}
	.hint {
		grid-column: 1 / -1;
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.hint :global(svg) {
		flex: none;
	}
	.warning {
		color: var(--warning-text);
	}
</style>
