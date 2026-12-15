<script lang="ts">
	import { untrack } from 'svelte';
	import type { ChecklistItem } from '$api/ChecklistItem';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { catalog, groupName } from './catalog.js';
	import CheckIcon from './CheckIcon.svelte';
	import { duplicateCheck, portName, isPort } from './positions.js';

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
	const icons = [
		{ icon: 'custom', label: 'Проверка' },
		{ icon: 'custom-port', label: 'Разъём' },
		...catalog
	];
	const positioned = $derived(isPort({ ...item, icon }));
	const suffix = $derived(positioned ? item.label.slice(base.length) : '');
	const candidate = $derived({
		key: item.key,
		label: label.trim() + suffix,
		group: group.trim(),
		icon,
		...(editing && positioned && item.position ? { position: item.position } : {})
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
		if (submitted || !valid) return;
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
	let palette = $state<HTMLDivElement>();
	$effect(() => {
		if (!palette) return;
		const selected = palette.querySelector<HTMLElement>('.chosen');
		if (selected)
			palette.scrollTop = selected.offsetTop - (palette.clientHeight - selected.offsetHeight) / 2;
	});
</script>

<Dialog open title={editing ? 'Изменить пункт' : 'Новый пункт'} {onclose}>
	<div class="fields">
		<TextInput
			label="Название пункта"
			maxlength={40 - suffix.length}
			bind:value={label}
			placeholder="Например, USB-C справа"
			error={duplicate ? 'В разделе уже есть такой пункт' : undefined}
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
		<fieldset>
			<legend>Значок <span>{icons.find((i) => i.icon === icon)?.label ?? item.label}</span></legend>
			<div class="icons" bind:this={palette}>
				{#each icons as choice (choice.icon)}
					<label title={choice.label} class:chosen={icon === choice.icon}>
						<input
							type="radio"
							name="check-icon"
							value={choice.icon}
							bind:group={icon}
							aria-label={'Значок ' + choice.label}
						/>
						<CheckIcon icon={choice.icon} size={20} />
					</label>
				{/each}
			</div>
		</fieldset>
	</div>
	{#snippet footer()}
		<Button onclick={onclose}>{ru.common.cancel}</Button>
		<Button variant="primary" onclick={apply} disabled={!valid}
			>{editing ? 'Готово' : 'Добавить'}</Button
		>
	{/snippet}
</Dialog>

<style>
	.fields {
		display: grid;
		gap: var(--space-3);
	}
	fieldset {
		min-width: 0;
		margin: 0;
		padding: 0;
		border: 0;
	}
	legend {
		color: var(--text-2);
		font-size: var(--text-sm);
		font-weight: 500;
		margin-bottom: var(--space-1);
	}
	legend span {
		color: var(--accent-text);
		margin-left: var(--space-2);
	}
	.icons {
		position: relative;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(var(--control-lg), 1fr));
		gap: var(--space-1);
		padding: var(--space-1);
		overflow-y: auto;
		max-height: min(35dvh, var(--popup-max-height));
	}
	:global([data-width='xs']) .icons {
		max-height: calc(100dvh - 21rem);
		min-height: var(--space-12);
	}
	label {
		display: grid;
		position: relative;
		place-items: center;
		min-height: var(--control-lg);
		border-radius: var(--radius-sm);
		color: var(--text-2);
		background: var(--surface-2);
	}
	label:hover {
		background: var(--surface-3);
	}
	label.chosen {
		background: var(--accent-soft);
		color: var(--accent-text);
		box-shadow: inset 0 0 0 1px var(--accent);
	}
	label:has(:focus-visible) {
		outline: 2px solid var(--focus);
	}
	input {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		margin: 0;
		opacity: 0;
		cursor: pointer;
	}
</style>
