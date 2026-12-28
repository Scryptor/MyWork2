<!-- A number of a template (millimetres, points) typed into a field: every value within the limits of the
     model (`Template::validate`) is an edit at once; anything else stays in the field with its mistake,
     shown once the field is left, and is not sent. `nullable`: an empty field is null. -->
<script lang="ts">
	import { getContext, onDestroy, untrack } from 'svelte';
	import { SHEET_CONTEXT, type SheetDraft } from '../sheet-draft.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { formatMm, parseMm } from '#lib/print/settings.svelte.js';
	import TextInput from '#lib/ui/TextInput.svelte';

	let {
		label,
		size = 'md',
		value,
		min,
		max,
		nullable = false,
		hint,
		onstart,
		onchange
	}: {
		label: string;
		size?: 'sm' | 'md';
		value: number | null;
		min: number;
		max: number;
		nullable?: boolean;
		hint?: string;
		onstart?: () => void;
		/** A value within the limits, as it is typed. */
		onchange: (n: number | null) => void;
	} = $props();

	const t = ru.templates;
	const sheet = getContext<(() => SheetDraft | null) | undefined>(SHEET_CONTEXT);
	const field = Symbol();
	onDestroy(() => sheet?.()?.invalidField(field, false));
	/** What is typed while the field is in use; null: the field shows the value. */
	let draft = $state<string | null>(null);
	let error = $state<string | undefined>();
	let last = untrack(() => value);
	$effect.pre(() => {
		if (value === last) return;
		last = value;
		untrack(() => sheet?.()?.invalidField(field, false));
		draft = null;
		error = undefined;
	});

	function mistake(text: string): string | undefined {
		if (nullable && text.trim() === '') return undefined;
		const n = parseMm(text);
		if (n === null) return t.notNumber;
		return n >= min && n <= max ? undefined : t.range(min, max);
	}

	// Сначала читаем ввод. При открытии операции в capture браузер успевает
	// перерисовать поле с прежним значением до срабатывания bind:value.
	function input(text: string) {
		onstart?.();
		apply(text);
	}

	function apply(text: string) {
		draft = text;
		const wrong = mistake(text);
		sheet?.()?.invalidField(field, wrong !== undefined);
		if (wrong === undefined) {
			error = undefined;
			last = text.trim() === '' ? null : parseMm(text);
			onchange(last);
		} else if (error !== undefined) error = wrong;
	}

	// Изменение полей листа может освободить место для уже введённого
	// отступа. Перепроверяем его при смене допустимых границ.
	$effect.pre(() => {
		if (!onstart || !error || draft === null || mistake(draft) === error) return;
		const text = draft;
		untrack(() => apply(text));
	});

	function leave() {
		if (draft === null) return;
		error = mistake(draft);
		if (error === undefined) draft = null;
	}
</script>

<TextInput
	{label}
	{size}
	{hint}
	inputmode="decimal"
	autocomplete="off"
	{error}
	bind:value={() => draft ?? (value === null ? '' : formatMm(value)), input}
	onblur={leave}
/>
