<script lang="ts">
	import { shortcutHint } from '#lib/design/workspace-keys.svelte.js';
	import { registerHotkey } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import Field from './Field.svelte';

	let {
		value = $bindable(''),
		ref = $bindable(null),
		minRows = 2,
		maxRows = 12,
		maxlength,
		placeholder,
		label,
		focusShortcut,
		hint,
		help,
		error,
		missing = false,
		required = false,
		readonly = false,
		disabled = false,
		onblur,
		id
	}: {
		value: string;
		/** The element itself, for a caret or a focus the caller moves. */
		ref?: HTMLTextAreaElement | null;
		minRows?: number;
		maxRows?: number;
		maxlength?: number;
		placeholder?: string;
		label?: string;
		focusShortcut?: string;
		hint?: string;
		/** «Что это?»: an icon right of the label with an explanation. */
		help?: string | readonly string[];
		error?: string;
		missing?: boolean;
		required?: boolean;
		readonly?: boolean;
		disabled?: boolean;
		onblur?: () => void;
		id?: string;
	} = $props();

	const uid = $props.id();
	const fid = $derived(id ?? uid);
	let el = $state<HTMLTextAreaElement | null>(null);
	$effect(() => {
		ref = el;
	});

	$effect(() => {
		const field = el;
		if (!focusShortcut || disabled || !field) return;
		return registerHotkey(focusShortcut, () => field.focus(), {
			allowInFields: true,
			allowWithOverlay: true,
			when: () => field.isConnected && layers.topKind !== 'popup' && layers.takesInput(field)
		});
	});

	// WebKit воспринимает Backspace в поле только для чтения как переход назад.
	function preventBackNavigation(event: KeyboardEvent) {
		if (event.key === 'Backspace') event.preventDefault();
	}

	function resize() {
		if (!el) return;
		const cs = getComputedStyle(el);
		const line = parseFloat(cs.lineHeight) || parseFloat(cs.fontSize) * 1.4;
		el.style.height = 'auto';
		const min = line * minRows;
		const max = line * maxRows;
		el.style.height = `${Math.min(Math.max(el.scrollHeight, min), max)}px`;
		el.style.overflowY = el.scrollHeight > max ? 'auto' : 'hidden';
	}

	$effect(() => {
		void value;
		resize();
	});

	$effect(() => {
		const field = el;
		if (!field || typeof ResizeObserver === 'undefined') return;
		let width = field.offsetWidth;
		const observer = new ResizeObserver(() => {
			const next = field.offsetWidth;
			if (next === width) return;
			width = next;
			if (width > 0) resize();
		});
		observer.observe(field);
		return () => observer.disconnect();
	});
</script>

<Field
	{label}
	shortcut={disabled ? undefined : focusShortcut}
	{hint}
	{help}
	{error}
	{required}
	id={fid}
>
	{#snippet children(f)}
		<div class="mw-box multiline" class:missing class:invalid={f.invalid} class:disabled>
			<textarea
				class="mw-input"
				id={f.id}
				bind:this={el}
				bind:value
				rows={minRows}
				{placeholder}
				{maxlength}
				{readonly}
				onkeydown={readonly ? preventBackNavigation : undefined}
				{disabled}
				{...focusShortcut && !disabled ? shortcutHint(focusShortcut) : {}}
				aria-describedby={f.describedBy}
				aria-invalid={f.invalid ? 'true' : undefined}
				aria-required={required ? 'true' : undefined}
				{onblur}></textarea>
		</div>
	{/snippet}
</Field>

<style>
	textarea {
		resize: none;
		height: auto;
		line-height: var(--leading-normal);
	}
</style>
