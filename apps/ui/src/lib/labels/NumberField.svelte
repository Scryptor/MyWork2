<script lang="ts">
	import type { SvelteSet } from 'svelte/reactivity';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { formatMm, parseMm } from '#lib/print/settings.svelte.js';
	let {
		label,
		value,
		min,
		max,
		integer = false,
		disabled = false,
		hint,
		help,
		onchange,
		oninvalid,
		errors,
		optional = false
	}: {
		label: string;
		value: number | null;
		min?: number;
		max?: number;
		integer?: boolean;
		disabled?: boolean;
		hint?: string;
		help?: string;
		onchange: (v: number | null) => void;
		errors?: SvelteSet<string>;
		oninvalid?: (bad: boolean) => void;
		optional?: boolean;
	} = $props();
	let draft = $state<string | null>(null);
	const text = $derived(draft ?? (value === null ? '' : formatMm(Math.round(value * 1000) / 1000)));
	function read(s: string) {
		const n = parseMm(s);
		return n !== null &&
			Number.isFinite(n) &&
			(!integer || Number.isSafeInteger(n)) &&
			n >= (min ?? -Infinity) &&
			n <= (max ?? Infinity)
			? n
			: null;
	}
	const invalid = $derived(read(text) === null && (!optional || !!text));
	const uid = $props.id();
	$effect(() => {
		const fields = errors;
		if (!fields || !invalid) return;
		fields.add(uid);
		return () => {
			fields.delete(uid);
		};
	});
	const range = $derived(
		[
			integer ? 'Целое число' : 'Число',
			min === undefined ? '' : 'от ' + formatMm(min),
			max === undefined ? '' : 'до ' + formatMm(max)
		]
			.join(' ')
			.trim()
	);
	function edit(s: string) {
		draft = s;
		onchange(read(s));
		oninvalid?.(read(s) === null && (!optional || !!s));
	}
</script>

<TextInput
	{label}
	{hint}
	{help}
	{disabled}
	inputmode={integer ? 'numeric' : 'decimal'}
	value={text}
	oninput={edit}
	onblur={() => {
		if (!invalid) draft = null;
	}}
	error={invalid ? range : undefined}
/>
