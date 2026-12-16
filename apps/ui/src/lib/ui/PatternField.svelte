<!-- Окно с ключом не привязано к высоте над полем и под ним. Кнопки остаются видны на телефоне. -->
<script lang="ts">
	import Grip from '@lucide/svelte/icons/grip';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import {
		PATTERN_SIZES,
		gridLabel,
		patternPoints,
		patternSize,
		patternReady,
		type PatternSize
	} from '#lib/orders/pattern.js';
	import Button from './Button.svelte';
	import Field from './Field.svelte';
	import PatternInput from './PatternInput.svelte';
	import Dialog from './Dialog.svelte';
	import SegmentedControl from './SegmentedControl.svelte';

	let {
		value,
		onchange,
		label,
		help,
		disabled = false,
		id
	}: {
		/** The points in their order: «1596»; empty — no pattern. */
		value: string;
		/** «Готово» with a pattern other than `value`: empty or of four points and more. */
		onchange: (value: string) => void;
		label: string;
		/** «Что это?»: an icon right of the label with an explanation. */
		help?: string | readonly string[];
		disabled?: boolean;
		id?: string;
	} = $props();

	const t = ru.pattern;
	const uid = $props.id();
	const fid = $derived(id ?? uid);
	const stateId = $derived(`${fid}-state`);

	let open = $state(false);
	const sizes = PATTERN_SIZES.map((value) => ({ value, label: gridLabel(value) }));
	let size = $state<PatternSize>(3);
	const emptyDrafts = () => ({ 3: '', 4: '', 5: '' });
	let drafts = $state(emptyDrafts());
	const draft = $derived(drafts[size]);

	function setOpen(next: boolean) {
		if (next && !open) {
			size = patternSize(value);
			drafts[size] = value;
		}
		if (!next) drafts = emptyDrafts();
		open = next;
	}

	// Только сброс на исходной сетке может удалить сохранённый ключ.
	const canTake = $derived(
		draft === '' ? !value || size === patternSize(value) : patternReady(draft)
	);
	function done() {
		if (!canTake) return;
		const selected = draft;
		setOpen(false);
		if (selected !== value) onchange(selected);
	}
	// Пока открыто окно, Ctrl/⌘+Enter подтверждает только рисунок.
	$effect(() => {
		if (open) return submitShortcut(done);
	});

	const text = $derived.by(() => {
		if (!value) return t.notSet;
		const count = t.set(countLabel(patternPoints(value).length, t.pointForms));
		const savedSize = patternSize(value);
		return savedSize === 3 ? count : `${count} · ${gridLabel(savedSize)}`;
	});
</script>

<Field {label} {help} id={fid}>
	{#snippet children(f)}
		<button
			id={f.id}
			type="button"
			class="mw-box select trigger"
			class:disabled
			{disabled}
			aria-haspopup="dialog"
			aria-expanded={open}
			aria-describedby={[f.describedBy, stateId].filter(Boolean).join(' ')}
			onclick={() => setOpen(true)}
			onkeydown={(event) => {
				// После «Готово» фокус здесь. Автоповтор не должен отправить сам заказ.
				if (event.key === 'Enter' && event.repeat) {
					event.preventDefault();
					event.stopPropagation();
				}
			}}
		>
			<span id={stateId} class="val" class:unset={value === ''}>{text}</span>
			<Grip size={16} aria-hidden="true" class="grip" />
		</button>
	{/snippet}
</Field>

<Dialog bind:open={() => open, setOpen} title={label} size="sm">
	<div class="body">
		<SegmentedControl label={t.gridSize} options={sizes} bind:value={size} />
		{#key size}
			<PatternInput {size} bind:value={drafts[size]} />
		{/key}
	</div>
	{#snippet footer()}
		<Button onclick={() => setOpen(false)}>{ru.common.cancel}</Button>
		<Button variant="primary" disabled={!canTake} onclick={done}>{t.done}</Button>
	{/snippet}
</Dialog>

<style>
	.trigger {
		justify-content: space-between;
		text-align: left;
		cursor: pointer;
	}
	.trigger:disabled {
		cursor: not-allowed;
	}
	.val {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.unset {
		color: var(--text-3);
	}
	.trigger:disabled .val {
		color: var(--text-disabled);
	}
	.trigger :global(.grip) {
		flex: none;
		color: var(--text-3);
	}
	.body {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		align-items: center;
	}
</style>
