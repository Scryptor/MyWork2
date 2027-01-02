<script lang="ts">
	import Keyboard from '@lucide/svelte/icons/keyboard';
	import X from '@lucide/svelte/icons/x';
	import { tick, type Snippet } from 'svelte';
	import {
		captureShortcut,
		shortcutHint,
		workspaceKeys
	} from '#lib/design/workspace-keys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Kbd from '#lib/ui/Kbd.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import { conditions, fields } from './catalog.js';
	import { entryName } from './editor.js';
	import { MAX_TEMPLATE_LENGTH, walkEntries } from './model.js';
	import { isMac } from '#lib/design/hotkeys.svelte.js';
	import { templateFields } from './templates.js';
	import { iconNames, type MenuEntry, type MenuIcon, type MenuSection } from './types.js';

	let {
		entry = $bindable(),
		items,
		section,
		labels,
		children
	}: {
		entry: MenuEntry;
		items: MenuEntry[];
		section: MenuSection;
		labels: Record<string, string>;
		children: Snippet;
	} = $props();
	const named = $derived(entry.kind === 'separator' ? null : entry);
	const action = $derived(entry.kind === 'command' ? entry : null);
	const shortcut = $derived(entry.kind === 'command' || entry.kind === 'text' ? entry : null);
	const text = $derived(entry.kind === 'text' ? entry : null);
	const icons = [
		{ value: 'auto', label: 'По умолчанию' },
		...Object.entries(iconNames).map(([value, label]) => ({ value, label }))
	];
	const visibility = $derived(
		Object.entries(conditions[section] ?? {}).map(([value, label]) => ({ value, label }))
	);
	const commands = $derived(Object.entries(labels).map(([value, label]) => ({ value, label })));
	const unknown = $derived(
		text && templateFields(text.template).find((key) => !Object.hasOwn(fields[section], key))
	);
	let title = $state<HTMLInputElement | null>(null);
	let editor = $state<HTMLTextAreaElement | null>(null);
	let insertionRefused = $state(false);
	let recording = $state(false);
	let issue = $state('');

	export function focusTitle() {
		title?.focus();
		title?.select();
	}
	export async function insert(key: string) {
		const area = editor;
		if (!area || !text) return;
		const token = '{' + key + '}';
		const next =
			area.value.slice(0, area.selectionStart) + token + area.value.slice(area.selectionEnd);
		insertionRefused = next.length > MAX_TEMPLATE_LENGTH;
		if (insertionRefused) {
			area.focus();
			return;
		}
		const position = area.selectionStart + token.length;
		text.template = next;
		await tick();
		area.focus();
		area.setSelectionRange(position, position);
	}

	function stop() {
		recording = false;
		issue = '';
	}
	function record(e: KeyboardEvent) {
		if (!recording || e.key === 'Tab' || !shortcut) return;
		e.preventDefault();
		e.stopPropagation();
		if (e.key === 'Escape') return stop();
		if (e.repeat) return;
		const spec = captureShortcut(e);
		if (spec === null) return;
		const duplicate = walkEntries(items).find(
			(i) => i !== shortcut && 'shortcut' in i && i.shortcut === spec
		);
		if (!workspaceKeys.acceptsMenuShortcut(spec) || duplicate) {
			const action = workspaceKeys.actionFor(spec);
			const key = shortcutHint(spec).title;
			if (duplicate)
				issue = 'Сочетание ' + key + ' занято пунктом «' + entryName(duplicate, labels) + '».';
			else if (action)
				issue = 'Сочетание ' + key + ' занято действием «' + ru.shortcuts[action] + '».';
			else
				issue =
					'Сочетание занято или недоступно. Нажмите ' +
					(isMac() ? '⌘ или ⌥' : 'Ctrl или Alt') +
					' с буквой или цифрой.';
			return;
		}
		shortcut.shortcut = spec;
		stop();
	}
</script>

<div class="properties">
	{#if named}
		<TextInput
			label="Название пункта"
			bind:ref={title}
			maxlength={100}
			placeholder={action ? labels[action.action] : undefined}
			bind:value={
				() => named?.label ?? '',
				(value) => {
					if (action && !value) delete action.label;
					else if (named) named.label = value;
				}
			}
		/>
		<Select
			label="Значок"
			items={icons}
			bind:value={
				() => named?.icon ?? 'auto',
				(value) => {
					if (named) named.icon = !value || value === 'auto' ? undefined : (value as MenuIcon);
				}
			}
		/>
		{#if action}
			<Select
				label="Действие"
				items={commands}
				placeholder={entryName(entry, labels)}
				bind:value={
					() => action?.action ?? null,
					(value) => {
						if (action && value) action.action = value;
					}
				}
			/>
		{/if}
		{#if visibility.length}
			<Select
				label="Показывать"
				items={[{ value: 'always', label: 'Всегда' }, ...visibility]}
				bind:value={
					() => named?.when ?? 'always',
					(value) => {
						if (named) named.when = value && value !== 'always' ? value : undefined;
					}
				}
			/>
		{/if}
		{#if shortcut}
			<div class="shortcut">
				<Button
					aria-label="Назначить сочетание"
					aria-pressed={recording}
					data-mw-shortcut-recording={recording ? '' : undefined}
					variant={recording ? 'primary' : 'secondary'}
					icon={Keyboard}
					onclick={(event) => {
						if (recording) return stop();
						if (event.currentTarget instanceof HTMLButtonElement) event.currentTarget.focus();
						recording = true;
					}}
					onkeydown={record}
					onblur={stop}
				>
					{#if recording}Нажмите клавиши
					{:else if shortcut.shortcut}<Kbd shortcut={shortcut.shortcut} hint={false} />
					{:else}Сочетание{/if}
				</Button>
				{#if shortcut.shortcut}
					<IconButton
						label="Убрать сочетание"
						icon={X}
						onclick={() => {
							if (shortcut) delete shortcut.shortcut;
						}}
					/>
				{/if}
			</div>
		{/if}
	{/if}
	{@render children()}
	{#if issue}<p role="alert">{issue}</p>{/if}
	{#if text}
		<div class="template">
			<Textarea
				label="Текст шаблона"
				bind:ref={editor}
				bind:value={
					() => text?.template ?? '',
					(value) => {
						if (text) text.template = value;
						insertionRefused = false;
					}
				}
				minRows={4}
				maxRows={8}
				maxlength={MAX_TEMPLATE_LENGTH}
				error={unknown ? 'Неизвестное поле «' + unknown + '»' : undefined}
				placeholder="Напишите текст и вставьте поля из списка ниже"
			/>
			{#if insertionRefused}
				<p role="alert">
					Поле не поместилось. Сократите текст шаблона до 16 384 знаков с учётом поля.
				</p>
			{/if}
			<div class="flags">
				<Checkbox
					label="Пропускать пустые строки"
					bind:checked={
						() => text?.omitEmpty ?? true,
						(value) => {
							if (text) text.omitEmpty = value;
						}
					}
				/>
				<Checkbox
					label="Показывать перед копированием"
					bind:checked={
						() => text?.preview ?? false,
						(value) => {
							if (text) text.preview = value;
						}
					}
				/>
			</div>
		</div>
	{/if}
</div>

<style>
	.properties {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(9.5rem, 100%), 1fr));
		align-items: end;
		gap: var(--space-2);
		padding: var(--space-3);
	}
	.properties:empty {
		display: none;
	}
	.flags,
	.shortcut {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-3);
	}
	.flags {
		margin-top: var(--space-2);
	}
	.template,
	p {
		grid-column: 1/-1;
	}
	p {
		margin: 0;
		color: var(--danger-text);
		font-size: var(--text-sm);
	}
</style>
