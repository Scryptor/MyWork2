<script lang="ts" module>
	/** The first field of the intake. */
	export const PHONE_ID = 'intake-phone';
</script>

<script lang="ts">
	import Undo2 from '@lucide/svelte/icons/undo-2';
	import Pencil from '@lucide/svelte/icons/pencil';
	import WandSparkles from '@lucide/svelte/icons/wand-sparkles';
	import UserRound from '@lucide/svelte/icons/user-round';
	import X from '@lucide/svelte/icons/x';
	import { tick, untrack } from 'svelte';
	import type { Client } from '$api/Client';
	import type { ClientListItem } from '$api/ClientListItem';
	import type { ClientListQuery } from '$api/ClientListQuery';
	import type { ClientSuggestionField } from '$api/ClientSuggestionField';
	import type { ClientPhone } from '$api/ClientPhone';
	import { errorMessage } from '#lib/api/client.js';
	import { getClient, suggestClients, listClients } from '#lib/api/clients.js';
	import { app } from '#lib/app/context.svelte.js';
	import { emitClientChanged } from '#lib/clients/events.js';
	import { createPagedList } from '#lib/app/paged-list.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import { displayName, formatPhone } from '#lib/format/index.js';
	import { adjustmentText } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Avatar from '#lib/ui/Avatar.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import LookupInput from '#lib/ui/LookupInput.svelte';
	import PhoneInput from '#lib/ui/PhoneInput.svelte';
	import Section from '#lib/ui/Section.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { clientSuggestion } from './client-suggestions.js';
	import IntakeClientDialog from './IntakeClientDialog.svelte';
	import { finishClientName, newClientName, type IntakeDraft } from './draft.js';

	let {
		draft = $bindable(),
		missingContact,
		defaultCountry,
		onaddphone,
		phoneError,
		sources,
		errors,
		onchosen
	}: {
		draft: IntakeDraft;
		missingContact: boolean;
		defaultCountry?: string;
		onaddphone?: () => void;
		phoneError?: { index: number; message: string };
		/** «Откуда узнали» of the dictionary. */
		sources: string[];
		errors: { contact?: string; phones?: string; client?: string };
		/** A client was chosen: the form goes on to the device. */
		onchosen?: (client: Client) => void;
	} = $props();

	const NAME_ID = 'intake-name';
	const t = ru.intake;
	const compact = $derived(display.phone && display.value.layoutWidth < 320);

	const numberByLabel = $derived(
		compact ||
			(!!defaultCountry && (display.phone ? display.value.layoutWidth < 390 : !display.cardColumns))
	);

	let chosen = $state.raw<Client | null>(null);
	let editing = $state(false);
	const canEdit = $derived(app.can('clients_edit') || app.can('orders_edit'));
	let chosenError = $state<string | null>(null);
	let retry = $state(0);
	const directory = createPagedList<ClientListItem, ClientListQuery>(listClients);
	let picking = $state(false);
	let query = $state('');
	let searched = $state('');
	let more = $state(false);
	let pickingId = $state<number | null>(null);
	let pickError = $state<string | null>(null);
	let requestId = 0;

	function openDirectory() {
		query = '';
		searched = '';
		pickError = null;
		picking = true;
	}

	$effect(() => {
		if (!picking) return;
		const q = query.trim();
		const load = () => {
			searched = q;
			more = false;
			pickError = null;
			directory.load({ query: q, sort: 'name' });
		};
		if (!q) untrack(load);
		else {
			const timer = setTimeout(load, 200);
			return () => clearTimeout(timer);
		}
	});

	function moreClients() {
		more = true;
		directory.loadMore();
	}

	$effect(() => {
		if (!picking) return;
		const unsubscribe = submitShortcut(() => {
			const [first] = directory.rows;
			if (first && directory.total === 1 && !directory.loading && query.trim() === searched)
				void pick(first.id);
		});
		return () => {
			unsubscribe();
			directory.dispose();
			requestId++;
			pickingId = null;
		};
	});

	async function pick(id: number) {
		if (pickingId !== null) return;
		const mine = ++requestId;
		pickingId = id;
		pickError = null;
		try {
			const client = await getClient(id);
			if (!picking || requestId !== mine) return;
			picking = false;
			choose(client);
		} catch (e) {
			if (picking && requestId === mine) pickError = t.clientFailed(errorMessage(e));
		} finally {
			if (mine === requestId) pickingId = null;
		}
	}

	// The chosen client as the server has them (also for a draft or a prefill that has only the number).
	$effect(() => {
		const id = draft.clientId;
		if (id === null) {
			chosen = null;
			chosenError = null;
			return;
		}
		if (untrack(() => chosen?.id) === id) return;
		void retry;
		let current = true;
		chosen = null;
		chosenError = null;
		getClient(id).then(
			(c) => {
				if (current) chosen = c;
			},
			(e: unknown) => {
				if (current) chosenError = t.clientFailed(errorMessage(e));
			}
		);
		return () => {
			current = false;
		};
	});

	function choose(c: Client) {
		chosen = c;
		chosenError = null;
		draft.clientId = c.id;
		draft.newClient = false;
		onchosen?.(c);
	}

	/** «+7 921 123-45-67 · жена · основной». */
	function phoneLine(p: ClientPhone, main: boolean): string {
		return [formatPhone(p.phone, p.country), p.note, main ? t.mainPhone : '']
			.filter(Boolean)
			.join(' · ');
	}

	async function focus(id: string) {
		await tick();
		document.getElementById(id)?.focus();
	}

	function other() {
		draft.newClient = false;
		draft.clientId = null;
		void focus(PHONE_ID);
	}

	const shownName = $derived.by(() => {
		const corrected = newClientName(draft);
		if (draft.nameCase !== 'pending') return corrected;
		// Проверяем всю строку (в том числе «ООО»), последнее слово оставляем до пробела.
		let start = draft.fullName.length;
		while (start > 0 && !/\s/u.test(draft.fullName.charAt(start - 1))) start--;
		return corrected.slice(0, start) + draft.fullName.slice(start);
	});

	// До ввода знаем выделение, после него — новое положение курсора.
	// Сравнения строк недостаточно, если рядом одинаковые буквы или вставка
	// поверх выделения совпадает с уже исправленным началом ФИО.
	let selection: { input: HTMLInputElement; start: number; end: number } | null = null;
	function beforeNameInput(event: InputEvent) {
		const input = event.target;
		if (input instanceof HTMLInputElement)
			selection = {
				input,
				start: input.selectionStart ?? 0,
				end: input.selectionEnd ?? input.value.length
			};
	}

	function editName(value: string) {
		const edit = selection;
		selection = null;
		const before = shownName;
		if (edit && draft.nameCase === 'pending' && before !== draft.fullName) {
			// Сохраняем исходный регистр только за пределами правки.
			const left = Math.min(edit.start, edit.input.selectionStart ?? 0);
			const right = Math.min(
				before.length - edit.end,
				value.length - (edit.input.selectionEnd ?? value.length)
			);
			let start = 0;
			while (start < left && before[start] === value[start]) start++;
			let end = 0;
			while (end < right && before.at(-1 - end) === value.at(-1 - end)) end++;
			draft.fullName =
				draft.fullName.slice(0, start) +
				value.slice(start, value.length - end) +
				draft.fullName.slice(before.length - end);
		} else draft.fullName = value;
		draft.nameCase = 'pending';
	}

	function addPhone() {
		onaddphone?.();
		draft.phones.push({ phone: '', note: '' });
		void focus(`intake-phone-${draft.phones.length - 1}`);
	}

	function undoName() {
		draft.nameCase = 'original';
	}

	function removePhone(i: number) {
		draft.phones.splice(i, 1);
		void focus(PHONE_ID);
	}
</script>

{#snippet addNumber()}
	<Button size="sm" class="add-phone" variant="ghost" onclick={addPhone}>{t.addPhone}</Button>
{/snippet}

{#snippet card(c: Client)}
	{@const name = displayName(c.full_name) || t.noName}
	<div class="head">
		<Avatar name={c.full_name || formatPhone(c.phones[0]?.phone ?? '', c.phones[0]?.country)} />
		{#if canEdit}
			<button
				class="edit-client"
				type="button"
				aria-label="{t.editClient} · {name}"
				title={t.editClient}
				onclick={() => (editing = true)}
				onkeydown={(event) => {
					// Фокус возвращается сюда до отпускания Enter. Повтор не должен принять заказ.
					if (event.key === 'Enter' && event.repeat) {
						event.preventDefault();
						event.stopPropagation();
					}
				}}
			>
				<strong>{name}</strong>
				<Pencil size={14} aria-hidden="true" />
			</button>
		{:else}
			<strong>{name}</strong>
		{/if}
	</div>
	{#if c.blacklisted}<Callout tone="danger">{t.blacklisted}</Callout>{/if}
	<div class="phones">
		{#each c.phones as p, i (i)}
			<span class="num">{phoneLine(p, i === 0 && c.phones.length > 1)}</span>
		{/each}
	</div>
	{#if c.discount_rule && ('amount' in c.discount_rule ? c.discount_rule.amount : c.discount_rule.percent_bps)}
		<p class="num">{ru.order.personal} · {adjustmentText(c.discount_rule)}</p>
	{/if}
	{#if c.address}<p>{c.address}</p>{/if}
	{#if c.source}<p class="muted">{t.sourceLine(c.source)}</p>{/if}
	{#if c.note}<p class="note">{c.note}</p>{/if}
{/snippet}

{#snippet suggestion(c: Client, field: ClientSuggestionField, query: string, country?: string)}
	{@const row = clientSuggestion(c, field, query, country)}
	{#each row.primary as part, index (index)}{#if part.match}<mark>{part.text}</mark
			>{:else}{part.text}{/if}{/each}{#if row.detail}{` · ${row.detail}`}{/if}
{/snippet}

<Section title={t.client} icon={UserRound} region>
	{#snippet actions()}
		<Button size="sm" onclick={openDirectory} aria-label={t.pickClient}
			>{compact ? t.pickClientShort : t.pickClient}</Button
		>
	{/snippet}
	{#if draft.clientId !== null}
		<section class="client" aria-label={t.chosen}>
			{#if chosen}
				{@render card(chosen)}
			{:else if chosenError}
				<Callout tone="danger">
					{chosenError}
					{#snippet actions()}
						<Button size="sm" onclick={() => retry++}>{ru.common.retry}</Button>
					{/snippet}
				</Callout>
			{:else}
				<p class="muted">{ru.common.loading}</p>
			{/if}
			{#if errors.client}<p class="error" role="alert">{errors.client}</p>{/if}
			<div class="actions">
				<Button size="sm" variant="ghost" onclick={other}>{t.otherClient}</Button>
			</div>
		</section>
	{:else}
		<div class="grid two" class:compact>
			<LookupInput
				id={PHONE_ID}
				label={t.phone}
				missing={missingContact}
				listLabel={t.found}
				help={ru.help.intake.phone}
				error={phoneError?.index === 0 ? phoneError.message : (errors.contact ?? errors.phones)}
				labelAction={numberByLabel ? addNumber : undefined}
				suffix={numberByLabel ? undefined : addNumber}
				phone
				defaultCountry={defaultCountry ??
					draft.phones[0]?.entry?.selected ??
					draft.phones[0]?.country}
				phoneRow={draft.phones[0]}
				onphone={(next) => (draft.phones[0] = next)}
				bind:value={draft.phones[0]!.phone}
				lookup={(q, signal, country) =>
					suggestClients(
						{ field: 'phone', q, ...(defaultCountry && country ? { country } : {}) },
						signal
					)}
				onpick={choose}
				manualLabel={t.newClient}
				bind:manual={draft.newClient}
				onmanual={() => void focus(NAME_ID)}
			>
				{#snippet option(c, q, country)}{@render suggestion(c, 'phone', q, country)}{/snippet}
			</LookupInput>
			<TextInput
				label={t.phoneNote}
				help={ru.help.intake.phoneNote}
				bind:value={draft.phones[0]!.note}
			/>
		</div>
		{#each draft.phones as p, i (i)}
			{#if i > 0}
				<div class="grid two">
					<PhoneInput
						id="intake-phone-{i}"
						label={t.phoneN(i + 1)}
						bind:value={p.phone}
						error={phoneError?.index === i ? phoneError.message : undefined}
						defaultCountry={defaultCountry ?? p.entry?.selected ?? p.country}
						row={p}
						onphone={(next) => (draft.phones[i] = next)}
					/>
					<div class="note-row">
						<TextInput label={t.phoneNoteN(i + 1)} bind:value={p.note} />
						<IconButton label={t.removePhone(i + 1)} icon={X} onclick={() => removePhone(i)} />
					</div>
				</div>
			{/if}
		{/each}
		<div class="grid two">
			<div
				onbeforeinput={beforeNameInput}
				onfocusout={() => {
					selection = null;
					finishClientName(draft);
				}}
			>
				<LookupInput
					id={NAME_ID}
					label={t.fullName}
					missing={missingContact}
					listLabel={t.found}
					bind:value={() => shownName, editName}
					error={errors.contact}
					lookup={(q, signal) => suggestClients({ field: 'name', q }, signal)}
					onpick={choose}
					manualLabel={t.newClient}
					bind:manual={draft.newClient}
				>
					{#snippet option(c, q)}{@render suggestion(c, 'name', q)}{/snippet}
				</LookupInput>
				{#if shownName !== draft.fullName}
					<div class="correction">
						{#if !compact}<WandSparkles size={14} aria-hidden="true" />{/if}
						<span role={draft.nameCase === 'corrected' ? 'status' : undefined}
							>{t.wasName(draft.fullName)}</span
						>
						{#if compact}
							<IconButton size="sm" label={ru.common.undo} icon={Undo2} onclick={undoName} />
						{:else}
							<Button variant="ghost" size="sm" icon={Undo2} onclick={undoName}
								>{ru.common.undo}</Button
							>
						{/if}
					</div>
				{/if}
			</div>
			<Combobox
				label={t.source}
				items={sources.map((value) => ({ value }))}
				bind:value={draft.source}
			/>
		</div>
		<TextInput label={t.address} bind:value={draft.address} />
	{/if}
</Section>

{#if editing && chosen}
	{#key chosen.id}
		<IntakeClientDialog
			client={chosen}
			{sources}
			{defaultCountry}
			{onaddphone}
			readonly={!canEdit}
			onchanged={(client) => {
				if (draft.clientId === client.id) chosen = client;
				emitClientChanged(client);
			}}
			onclose={() => (editing = false)}
		/>
	{/key}
{/if}

<Dialog bind:open={picking} title={t.directory}>
	<div class="grid">
		<TextInput
			label={t.directorySearch}
			type="search"
			placeholder={t.directoryHint}
			bind:value={query}
			disabled={pickingId !== null}
		/>
		{#if pickError}<Callout tone="danger">{pickError}</Callout>{/if}
		{#if query.trim() !== searched || (directory.loading && !more)}
			<p role="status">{ru.common.loading}</p>
		{:else}
			<div class="results">
				{#each directory.rows as c (c.id)}
					<button
						class="result"
						type="button"
						disabled={pickingId !== null}
						aria-busy={pickingId === c.id}
						onclick={() => void pick(c.id)}
					>
						<strong>{displayName(c.full_name) || t.noName}</strong>
						{#if c.blacklisted}<span class="error">{t.blacklisted}</span>{/if}
						{#each c.phones as p, i (i)}
							<span class="num">{phoneLine(p, i === 0 && c.phones.length > 1)}</span>
						{/each}
						{#if c.source}<span class="muted">{t.sourceLine(c.source)}</span>{/if}
					</button>
				{:else}
					{#if !directory.error}<p role="status">{ru.common.nothingFound}</p>{/if}
				{/each}
			</div>
			{#if directory.error}
				<Callout tone="danger">{errorMessage(directory.error)}</Callout>
				<Button
					onclick={() =>
						directory.rows.length
							? moreClients()
							: directory.load({ query: searched, sort: 'name' })}>{ru.common.retry}</Button
				>
			{:else if directory.rows.length < directory.total}
				<Button busy={directory.loading} onclick={moreClients}>{ru.card.showMore}</Button>
			{/if}
		{/if}
	</div>
</Dialog>

<style>
	.results {
		display: grid;
		max-height: 45dvh;
		overflow-y: auto;
	}
	.result {
		display: flex;
		flex-direction: column;
		align-items: start;
		gap: var(--space-1);
		border: 0;
		border-bottom: 1px solid var(--border);
		padding: var(--space-2);
		background: transparent;
		text-align: start;
		color: var(--text);
		font: inherit;
		overflow-wrap: anywhere;
		cursor: pointer;
	}
	.result:hover,
	.result:focus-visible {
		background: var(--accent-soft);
	}

	.grid {
		display: grid;
		gap: var(--space-3);
	}
	.grid.two {
		/* На границе двух колонок оставляем место для полного номера и кнопки. */
		grid-template-columns: minmax(min(57%, 17rem), 1fr) minmax(0, 1fr);
	}
	.grid :global(.add-phone.btn) {
		padding-inline: var(--space-2);
		color: var(--accent-text);
	}
	.grid :global(.mw-affix .add-phone.btn) {
		margin-inline-end: calc(-1 * var(--space-2));
	}
	.grid.compact :global(.mw-box) {
		padding-inline: var(--space-2);
	}
	.grid.compact :global(.add-phone.btn) {
		padding-inline: 0;
		font-size: var(--text-sm);
	}
	.note-row {
		display: flex;
		align-items: flex-end;
		gap: var(--space-2);
	}
	.note-row > :global(:first-child) {
		flex: 1 1 auto;
	}
	.correction {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-1);
		padding: var(--space-0-5) 0 var(--space-0-5) var(--space-2);
		border-radius: var(--radius-sm);
		background: var(--accent-soft);
		color: var(--accent-text);
		font-size: var(--text-sm);
	}
	.correction span {
		flex: 1;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.correction > :global(button) {
		color: inherit;
		font-size: inherit;
	}
	mark {
		background: var(--accent-soft);
		color: var(--accent-text);
		font-weight: 700;
	}
	.client {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.client p {
		margin: 0;
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.edit-client {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1-5);
		min-width: 0;
		min-height: var(--control-md);
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--accent-text);
		font: inherit;
		text-align: start;
		cursor: pointer;
	}
	.edit-client :global(svg) {
		flex: none;
	}
	.edit-client:hover strong,
	.edit-client:focus-visible strong {
		text-decoration: underline;
	}
	.phones {
		display: flex;
		flex-direction: column;
	}
	.muted {
		color: var(--text-3);
	}
	.note {
		white-space: pre-line;
	}
	.error {
		color: var(--danger-text);
	}
	.actions {
		display: flex;
		gap: var(--space-2);
	}
	:global([data-width='xs']) .grid.two {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
