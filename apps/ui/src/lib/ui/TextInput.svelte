<script lang="ts">
	import { shortcutHint } from '#lib/design/workspace-keys.svelte.js';
	import type { Snippet } from 'svelte';
	import type { HTMLInputAttributes } from 'svelte/elements';
	import Eye from '@lucide/svelte/icons/eye';
	import EyeOff from '@lucide/svelte/icons/eye-off';
	import { ru } from '#lib/i18n/ru.js';
	import Field from './Field.svelte';

	let {
		value = $bindable(''),
		ref = $bindable(null),
		ariaLabel,
		focusShortcut,
		type = 'text',
		placeholder,
		revealable = false,
		prefix,
		suffix,
		size = 'md',
		readonly = false,
		autofocus = false,
		inputmode,
		autocomplete,
		autocapitalize,
		autocorrect,
		spellcheck,
		maxlength,
		name,
		oninput,
		onblur,
		onenter,
		label,
		hint,
		help,
		error,
		required = false,
		disabled = false,
		id
	}: {
		value: string;
		ref?: HTMLInputElement | null;
		/** The name of the field when there is no visible `label` (a filter, a search box). */
		ariaLabel?: string;
		focusShortcut?: string;
		type?: 'text' | 'search' | 'password' | 'tel' | 'email';
		placeholder?: string;
		revealable?: boolean;
		prefix?: Snippet;
		suffix?: Snippet;
		size?: 'sm' | 'md';
		readonly?: boolean;
		autofocus?: boolean;
		inputmode?: HTMLInputAttributes['inputmode'];
		/** For a password manager: `username`, `current-password`, `new-password`. */
		autocomplete?: HTMLInputAttributes['autocomplete'];
		autocapitalize?: HTMLInputAttributes['autocapitalize'];
		autocorrect?: HTMLInputAttributes['autocorrect'];
		spellcheck?: HTMLInputAttributes['spellcheck'];
		maxlength?: number;
		name?: string;
		oninput?: (v: string) => void;
		onblur?: (event: FocusEvent) => void;
		/** Enter in the field (not while a word is being composed). */
		onenter?: () => void;
		label?: string;
		hint?: string;
		/** «Что это?»: an icon right of the label with an explanation. */
		help?: string | readonly string[];
		error?: string;
		required?: boolean;
		disabled?: boolean;
		id?: string;
	} = $props();

	const uid = $props.id();
	const fid = $derived(id ?? uid);
	let revealed = $state(false);
	const shownType = $derived(type === 'password' && revealed ? 'text' : type);
</script>

<Field {label} {hint} {help} {error} {required} id={fid}>
	{#snippet children(f)}
		<div class="mw-box {size}" class:invalid={f.invalid} class:disabled>
			{#if prefix}<span class="mw-affix">{@render prefix()}</span>{/if}
			<!-- svelte-ignore a11y_autofocus -->
			<input
				class="mw-input"
				id={f.id}
				type={shownType}
				bind:value
				bind:this={ref}
				aria-label={ariaLabel}
				{...focusShortcut && !disabled ? shortcutHint(focusShortcut) : {}}
				{placeholder}
				{readonly}
				{disabled}
				{autofocus}
				{inputmode}
				{autocomplete}
				{autocapitalize}
				{autocorrect}
				{spellcheck}
				{maxlength}
				{name}
				aria-describedby={f.describedBy}
				aria-invalid={f.invalid ? 'true' : undefined}
				aria-required={required ? 'true' : undefined}
				oninput={() => oninput?.(value)}
				{onblur}
				onkeydown={(e) => {
					if (e.key === 'Enter' && !e.isComposing) onenter?.();
				}}
			/>
			{#if type === 'password' && revealable}
				<button
					type="button"
					class="reveal"
					{disabled}
					aria-pressed={revealed}
					aria-label={revealed ? ru.fields.hidePassword : ru.fields.showPassword}
					onclick={() => (revealed = !revealed)}
				>
					{#if revealed}<EyeOff size={16} aria-hidden="true" />{:else}<Eye
							size={16}
							aria-hidden="true"
						/>{/if}
				</button>
			{/if}
			{#if suffix}<span class="mw-affix">{@render suffix()}</span>{/if}
		</div>
	{/snippet}
</Field>

<style>
	.reveal {
		display: inline-flex;
		align-items: center;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-3);
		cursor: pointer;
	}
	@media (pointer: coarse) {
		.reveal {
			justify-content: center;
			min-width: var(--control-md);
			min-height: var(--control-md);
			margin: 0 calc(-1 * var(--space-3));
		}
	}
	.reveal:hover {
		color: var(--text);
	}
</style>
