<script lang="ts">
	import { tick, untrack, type Snippet } from 'svelte';
	import { currencySymbol } from '#lib/format/currency.svelte.js';
	import { formatMoney, parseMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Field from './Field.svelte';

	let {
		value = $bindable(null),
		invalid = $bindable(false),
		nullable = true,
		currency,
		suffix,
		max,
		rangeError,
		placeholder,
		label,
		hint,
		help,
		error,
		required = false,
		disabled = false,
		id
	}: {
		value: number | null;
		/** Out: the text is not an amount (the value keeps the last amount typed); forms do not submit. */
		invalid?: boolean;
		nullable?: boolean;
		/** The symbol after the amount; the currency of the settings unless given. */
		currency?: string;
		suffix?: Snippet;
		max?: number;
		rangeError?: string;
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

	const uid = $props.id();
	const fid = $derived(id ?? uid);
	let focused = $state(false);
	/** The user typed in the field since it got focus: the text is theirs, not a copy of the value. */
	let dirty = false;
	/** What the field shows while focused or wrong: the typed text, or the value as plain digits. */
	let text = $state('');
	/** The error shows once the field is left or Enter is pressed and goes as soon as the text is an amount. */
	let showError = $state(false);
	/** The value the text stands for; any other value came from outside (another record, an undo). */
	let synced: number | null | undefined;

	function plain(v: number | null): string {
		return v === null ? '' : formatMoney(v, { currency: null }).replace(/\s/g, '');
	}

	/** Empty is null (0 when not nullable); undefined when the text is not an amount. */
	function amountOf(t: string): number | null | undefined {
		if (t.trim() === '') return nullable ? null : 0;
		const n = parseMoney(t);
		return n === null || (max !== undefined && n > max) ? undefined : n;
	}

	// A value from outside replaces the text, unless the field has focus: the user's own text stays until
	// they leave it, then the field shows the value (see `leave`).
	$effect.pre(() => {
		const v = value;
		const bad = invalid;
		untrack(() => {
			// Кнопка формы может восстановить прежнюю сумму, изменив только invalid.
			if ((v === synced && (bad || !showError)) || (focused && dirty)) return;
			synced = v;
			text = plain(v);
			showError = false;
			if (invalid) invalid = false;
		});
	});

	const shown = $derived(
		focused || showError ? text : value === null ? '' : formatMoney(value, { currency: null })
	);

	/** The value changes only here, as the user types: an amount is written at once, anything else is not. */
	function input(next: string) {
		text = next;
		dirty = true;
		const amount = amountOf(next);
		if (amount === undefined) {
			if (!invalid) invalid = true;
			return;
		}
		showError = false;
		synced = amount;
		// При ошибке форма могла снять ожидающую запись. Сначала восстанавливаем
		// корректную сумму в прежних единицах, затем снимаем признак ошибки.
		if (invalid || amount !== value) value = amount;
		if (invalid) invalid = false;
	}

	function leave() {
		focused = false;
		const own = dirty;
		dirty = false;
		if (own && value !== synced) {
			// the value changed from outside while the user was typing
			synced = value;
			text = plain(value);
			showError = false;
			if (invalid) invalid = false;
			return;
		}
		showError = invalid;
	}
</script>

<Field
	{label}
	{hint}
	{help}
	error={error ?? (showError ? (rangeError ?? ru.fields.moneyError) : undefined)}
	{required}
	id={fid}
>
	{#snippet children(f)}
		<div class="mw-box" class:invalid={f.invalid} class:disabled>
			<input
				class="mw-input num"
				id={f.id}
				inputmode="decimal"
				autocomplete="off"
				{placeholder}
				{disabled}
				value={shown}
				aria-describedby={f.describedBy}
				aria-invalid={f.invalid ? 'true' : undefined}
				aria-required={required ? 'true' : undefined}
				onfocus={(e) => {
					if (!showError) text = plain(value);
					focused = true;
					dirty = false;
					// «1 000» becomes «1000» and the caret drops to the end: select it all once the text is
					// there, so that typing replaces the amount (a click puts the caret where it landed after).
					const input = e.currentTarget;
					void tick().then(() => {
						if (document.activeElement === input && !dirty) input.select();
					});
				}}
				oninput={(e) => input(e.currentTarget.value)}
				onblur={leave}
				onkeydown={(e) => {
					if (e.key === 'Enter') showError = invalid;
				}}
			/>
			{#if suffix}{@render suffix()}{:else}<span class="mw-affix"
					>{currency ?? currencySymbol()}</span
				>{/if}
		</div>
	{/snippet}
</Field>
