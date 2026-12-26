<script lang="ts">
	import { untrack } from 'svelte';
	import { formatPhone, phoneDigits } from '#lib/format/phone.js';
	import type { ClientPhone } from '$api/ClientPhone';
	import type { PhoneDraft } from '#lib/format/phone-entry.js';
	import Field from './Field.svelte';
	import PhoneCountry from './PhoneCountry.svelte';
	import { phoneField } from './phone-field.svelte.js';

	let {
		value = $bindable(''),
		defaultCountry,
		row,
		onphone,
		oncommit,
		placeholder,
		label,
		hint,
		help,
		error,
		required = false,
		disabled = false,
		id
	}: {
		value?: string;
		defaultCountry?: string;
		row?: PhoneDraft;
		onphone?: (next: PhoneDraft) => void;
		oncommit?: (next: ClientPhone) => void;
		placeholder?: string;
		label?: string;
		hint?: string;
		/** «Что это?»: an icon right of the label with an explanation. */
		help?: string | readonly string[];
		error?: string;
		required?: boolean;
		disabled?: boolean;
		id?: string;
	} = $props();

	let input = $state<HTMLInputElement | null>(null);
	const field = phoneField({
		get row() {
			return row ?? { phone: value, note: '' };
		},
		get defaultCountry() {
			return defaultCountry;
		},
		get disabled() {
			return disabled;
		},
		get onphone() {
			return onphone;
		},
		get oncommit() {
			return oncommit;
		}
	});

	/** Escape и переход по истории могут убрать поле без события blur. */
	export function hasPhoneEdit(includeIncomplete = false) {
		return field.readyToCommit || (includeIncomplete && field.hasInvalidEdit);
	}

	export function finishPhone() {
		if (!defaultCountry) return true;
		field.finish();
		return !field.error;
	}

	const uid = $props.id();
	const fid = $derived(id ?? uid);
	let focused = $state(false);
	/** The user typed in the field since it got focus: the text is theirs, not a copy of the value. */
	let dirty = false;
	let text = $state('');
	/** The digits the text stands for; any other value came from outside (another record). */
	let synced: string | undefined;

	// A number from outside replaces the text, unless the field has focus: the user's own text stays until
	// they leave it, then the field shows the value.
	$effect.pre(() => {
		const v = value;
		untrack(() => {
			if (v === synced || (focused && dirty)) return;
			synced = v;
			text = formatPhone(v);
		});
	});

	const shown = $derived(defaultCountry ? field.shown : focused ? text : formatPhone(value));
</script>

<Field {label} {hint} {help} error={(defaultCountry && field.error) || error} {required} id={fid}>
	{#snippet children(f)}
		<div class="mw-box" class:invalid={f.invalid} class:disabled>
			{#if defaultCountry}
				<PhoneCountry
					country={field.country}
					code={field.code}
					onopen={field.open}
					onclose={field.close}
					onblur={field.blur}
					onselect={field.select}
					{input}
					{disabled}
				/>
			{/if}
			<input
				bind:this={input}
				onbeforeinput={defaultCountry ? field.beforeinput : undefined}
				onpaste={defaultCountry ? field.paste : undefined}
				oncopy={defaultCountry ? field.copy : undefined}
				onkeydown={defaultCountry ? field.keydown : undefined}
				class="mw-input num"
				id={f.id}
				type="tel"
				inputmode="tel"
				autocomplete="off"
				{placeholder}
				{disabled}
				value={shown}
				aria-describedby={f.describedBy}
				aria-invalid={f.invalid ? 'true' : undefined}
				aria-required={required ? 'true' : undefined}
				onfocus={() => {
					if (defaultCountry) return;
					text = formatPhone(value);
					focused = true;
				}}
				oninput={(e) => {
					if (defaultCountry) return field.input(e);
					text = e.currentTarget.value;
					dirty = true;
					const digits = phoneDigits(text);
					synced = digits;
					if (digits !== value) value = digits;
				}}
				onblur={(e) => {
					if (defaultCountry) return field.blur(e);
					focused = false;
					dirty = false;
					synced = value;
				}}
			/>
		</div>
	{/snippet}
</Field>
