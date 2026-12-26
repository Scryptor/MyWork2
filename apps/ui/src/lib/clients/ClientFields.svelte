<!-- The fields of a client (spec 6.6): text is saved a moment after the last key or on leaving the field,
     choices, switches and changes of the phone list at once. The phones are one list: the first number is
     the main one, each has a note. A conflict marks the disputed fields like in an order. -->
<script lang="ts">
	import AdjustmentInput from '#lib/ui/AdjustmentInput.svelte';
	import { adjustmentText } from '#lib/format/money.js';
	import type { PriceAdjustment } from '$api/PriceAdjustment';
	import NotebookPen from '@lucide/svelte/icons/notebook-pen';
	import UserRound from '@lucide/svelte/icons/user-round';
	import X from '@lucide/svelte/icons/x';
	import { onMount, tick, type Snippet } from 'svelte';
	import type { Client } from '$api/Client';
	import type { ClientPhone } from '$api/ClientPhone';
	import { formatPhone } from '#lib/format/phone.js';
	import { ru } from '#lib/i18n/ru.js';
	import type { Autosave } from '#lib/orders/autosave.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import FieldDispute from '#lib/ui/FieldDispute.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import PhoneInput from '#lib/ui/PhoneInput.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import type { ClientConflict, ClientField, ClientValues } from './editor.svelte.js';
	import { sameValue } from '#lib/orders/merge.js';
	import { asPrimary, typedNumber } from './phones.js';

	let {
		client,
		autosave,
		sources,
		defaultCountry,
		onaddphone,
		focusName = false,
		discountInvalid = $bindable(false),
		readonly = false,
		errors = {},
		conflicts = new Map(),
		flashed = new Set(),
		onkeep,
		ontake,
		onflashend
	}: {
		client: Client;
		defaultCountry?: string;
		onaddphone?: () => void;
		focusName?: boolean;
		discountInvalid?: boolean;
		autosave: Autosave<ClientValues>;
		/** The dictionary «Откуда узнали». */
		sources: string[];
		/** No editing (no right to edit clients). */
		readonly?: boolean;
		/** What the server said is wrong with a field. */
		errors?: Partial<Record<ClientField, string>>;
		conflicts?: ReadonlyMap<ClientField, ClientConflict>;
		flashed?: ReadonlySet<ClientField>;
		onkeep?: (field: ClientField) => void;
		ontake?: (field: ClientField) => void;
		onflashend?: (field: ClientField) => void;
	} = $props();

	const t = ru.client;
	const o = ru.order;
	const LABELS: Record<ClientField, string> = {
		full_name: t.fullName,
		phones: t.phones,
		address: t.address,
		note: t.note,
		source: t.source,
		discount_rule: o.personal,
		blacklisted: t.blacklisted
	};

	/** What the field shows: own unsaved value, or the client's. */
	const shown = <K extends ClientField>(f: K): ClientValues[K] => autosave.value(f, client[f]);
	const sourceItems = $derived(sources.map((value) => ({ value })));

	// The phones. A row added by «＋ номер» stays here until it gets a number: an empty row is not sent.
	const phones = $derived(shown('phones'));
	let draft = $state<ClientPhone | null>(null);
	const rows = $derived(draft ? [...phones, draft] : phones);
	/** Disputed phones are only decided by «Оставить моё» / «Взять новое»: typing would settle them. */
	const phonesLocked = $derived(readonly || conflicts.has('phones'));
	const phoneInputs = $state<(ReturnType<typeof PhoneInput> | null)[]>([]);

	export function hasPhoneEdit(includeIncomplete = false) {
		return phoneInputs.some((input) => input?.hasPhoneEdit(includeIncomplete));
	}

	export function finishPhones() {
		let valid = true;
		for (const input of phoneInputs) {
			if (input && !input.finishPhone()) valid = false;
		}
		return valid;
	}

	// Приём может открыть вторую карточку поверх справочника.
	const id = $props.id();
	const nameId = `${id}-full-name`;
	const numberId = (i: number) => `${id}-phone-${i}`;
	const addId = `${id}-add-phone`;

	onMount(() => {
		if (focusName) void focus(nameId);
	});

	async function focus(id: string) {
		await tick();
		document.getElementById(id)?.focus();
	}

	/** The row typed in now and its number when typing began (null: it was the row of «＋ номер»). */
	let typing: { index: number; before: string | null } | null = null;

	/**
	 * Typing a number. A number goes from MIN_PHONE_DIGITS digits on; erasing it with Backspace sends no
	 * piece of it: below that the row keeps its number from before typing (shown again on leaving the
	 * field), and only «Убрать номер» takes it away.
	 */
	function setNumber(i: number, digits: string) {
		if (typing?.index !== i) typing = { index: i, before: phones[i]?.phone ?? null };
		const next = typedNumber(phones, draft, i, digits, typing.before);
		draft = next.draft;
		if (!sameValue(next.phones, phones)) autosave.edit('phones', next.phones);
	}

	function commitNumber(i: number, next: ClientPhone) {
		if (phonesLocked) return;
		const updated = i < phones.length ? phones.with(i, next) : [...phones, next];
		if (i === phones.length) draft = null;
		autosave.commit('phones', updated);
	}

	function setNote(i: number, note: string) {
		if (i < phones.length) autosave.edit('phones', phones.with(i, { ...phones[i]!, note }));
		else if (draft) draft = { ...draft, note };
	}

	function addPhone() {
		if (!draft) {
			onaddphone?.();
			draft = { phone: '', note: '' };
		}
		void focus(numberId(phones.length));
	}

	function removePhone(i: number) {
		if (i < phones.length) autosave.commit('phones', phones.toSpliced(i, 1));
		else draft = null;
		void focus(i > 0 ? numberId(i - 1) : addId);
	}

	function makePrimary(i: number) {
		autosave.commit('phones', asPrimary(phones, i));
		void focus(numberId(0));
	}

	/**
	 * Leaving a field saves what was typed in it; then it shows the value as the server keeps it. Another
	 * window taking focus (Alt-Tab) is not leaving.
	 */
	function leave(e: FocusEvent) {
		typing = null;
		void autosave.flush().catch(() => {});
		if (e.relatedTarget === null || !document.hasFocus()) return;
		autosave.release();
	}

	const flash = (f: ClientField) => flashed.has(f);

	function asText(f: ClientField, v: unknown): string {
		if (f === 'discount_rule') return adjustmentText(v as PriceAdjustment);
		if (typeof v === 'boolean') return v ? o.yes : o.no;
		if (Array.isArray(v)) {
			const list = (v as ClientPhone[])
				.map((p) => [formatPhone(p.phone, p.country), p.note].filter(Boolean).join(' '))
				.join(', ');
			return list || o.empty;
		}
		if (v === null || v === '') return o.empty;
		return String(v);
	}
</script>

{#snippet dispute(f: ClientField)}
	{@const c = conflicts.get(f)}
	{#if c}
		<FieldDispute
			label={LABELS[f]}
			theirs={asText(f, c.theirs)}
			onkeep={() => onkeep?.(f)}
			ontake={() => ontake?.(f)}
		/>
	{/if}
{/snippet}

{#snippet flashable(f: ClientField, body: Snippet)}
	<div class="flashable" class:flash={flash(f)} onanimationend={() => onflashend?.(f)}>
		{@render body()}
		{@render dispute(f)}
	</div>
{/snippet}

<div class="fields" onfocusout={leave}>
	{#if conflicts.size > 0}
		<Callout tone="warning" title={t.conflictTitle}>{o.conflictText}</Callout>
	{/if}

	{#snippet name()}
		<TextInput
			id={nameId}
			label={t.fullName}
			autocomplete="off"
			disabled={readonly}
			error={errors.full_name}
			bind:value={() => shown('full_name'), (v) => autosave.edit('full_name', v)}
		/>
	{/snippet}

	{#snippet list()}
		{#each rows as p, i (i)}
			{@const real = i < phones.length}
			<div
				class="phone"
				class:international={!!defaultCountry}
				role="group"
				aria-label={t.phoneGroup(i + 1)}
			>
				{#key defaultCountry && [p.country, p.phone].join('/')}
					<PhoneInput
						bind:this={phoneInputs[i]}
						id={numberId(i)}
						label={i === 0 ? t.phone : t.phoneN(i + 1)}
						hint={i === 0 && rows.length > 1 ? t.primary : undefined}
						disabled={phonesLocked}
						{defaultCountry}
						row={p}
						oncommit={(next) => commitNumber(i, next)}
						bind:value={() => p.phone, (v) => setNumber(i, v)}
					/>
				{/key}
				<div class="note">
					<TextInput
						label={i === 0 ? t.phoneNote : t.phoneNoteN(i + 1)}
						autocomplete="off"
						disabled={phonesLocked}
						bind:value={() => p.note, (v) => setNote(i, v)}
					/>
					{#if !phonesLocked}
						<IconButton label={t.removePhone(i + 1)} icon={X} onclick={() => removePhone(i)} />
					{/if}
				</div>
				{#if i > 0 && real && !phonesLocked}
					<div class="primary">
						<Button size="sm" variant="ghost" onclick={() => makePrimary(i)}>{t.makePrimary}</Button
						>
					</div>
				{/if}
			</div>
		{/each}
		{#if errors.phones}<p class="error" role="alert">{errors.phones}</p>{/if}
	{/snippet}

	{#snippet address()}
		<TextInput
			label={t.address}
			autocomplete="off"
			disabled={readonly}
			bind:value={() => shown('address') ?? '', (v) => autosave.edit('address', v)}
		/>
	{/snippet}

	{#snippet source()}
		<Combobox
			label={t.source}
			items={sourceItems}
			disabled={readonly}
			bind:value={() => shown('source') ?? '', (v) => autosave.edit('source', v)}
			onselect={(v) => autosave.commit('source', v)}
		/>
	{/snippet}

	{#snippet note()}
		<Textarea
			label={t.note}
			help={ru.help.clients.note}
			minRows={2}
			disabled={readonly}
			bind:value={() => shown('note') ?? '', (v) => autosave.edit('note', v)}
		/>
	{/snippet}

	{#snippet discount()}
		<AdjustmentInput
			label={o.personal}
			disabled={readonly}
			error={errors.discount_rule}
			oninvalid={() => autosave.discard('discount_rule')}
			bind:invalid={discountInvalid}
			bind:value={() => shown('discount_rule'), (v) => autosave.edit('discount_rule', v)}
		/>
	{/snippet}

	{#snippet blacklisted()}
		<Switch
			label={t.blacklisted}
			help={ru.help.clients.blacklisted}
			disabled={readonly}
			bind:checked={() => shown('blacklisted'), (v) => autosave.commit('blacklisted', v)}
		/>
	{/snippet}

	<Card padding="sm">
		<Section title={t.contacts} icon={UserRound} region>
			{#snippet actions()}
				<HelpHint title={t.phones} text={ru.help.clients.phones} />
				{#if !phonesLocked}
					<Button id={addId} size="sm" onclick={addPhone}>{t.addPhone}</Button>
				{/if}
			{/snippet}
			{@render flashable('full_name', name)}
			{@render flashable('phones', list)}
			{#if client.address !== null}{@render flashable('address', address)}{/if}
		</Section>
	</Card>

	<Card padding="sm">
		<Section title={o.service} icon={NotebookPen} region>
			<div class="pair">
				{#if client.source !== null}{@render flashable('source', source)}{/if}
				{@render flashable('discount_rule', discount)}
			</div>
			{#if client.note !== null}{@render flashable('note', note)}{/if}
			<div class="flag">{@render flashable('blacklisted', blacklisted)}</div>
		</Section>
	</Card>
</div>

<style>
	.fields {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.fields :global(.mw-box) {
		background: var(--surface-2);
	}
	.fields :global(.mw-box.multiline) {
		padding-block: var(--space-1-5);
	}
	.flag {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	.pair,
	.phone {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		align-items: start;
		gap: var(--space-1) var(--space-3);
	}
	.phone.international {
		/* В узкой панели оставляем место для трёхзначного кода страны. */
		grid-template-columns: minmax(min(55%, 14rem), 1fr) minmax(0, 1fr);
	}
	.note {
		display: flex;
		align-items: flex-end;
		gap: var(--space-1);
	}
	.note > :global(:first-child) {
		flex: 1 1 auto;
		min-width: 0;
	}
	.primary {
		grid-column: 1 / -1;
		margin-top: calc(-1 * var(--space-1));
	}
	.error {
		margin: 0;
		color: var(--danger-text);
		font-size: var(--text-sm);
	}
	.flashable {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
		border-radius: var(--radius-md);
	}
	/* Taken from another computer: a short highlight (spec 6.2). */
	.flash {
		animation: flash var(--duration-flash) var(--ease-out);
	}
	@keyframes flash {
		from {
			background: var(--warning-soft);
			box-shadow: 0 0 0 var(--space-1) var(--warning-soft);
		}
	}
	:global([data-width='xs']) .pair,
	:global([data-width='xs']) .phone {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='xs']) .phone + .phone {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
</style>
