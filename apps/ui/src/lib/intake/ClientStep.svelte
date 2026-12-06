<script lang="ts" module>
	/** The first field of the intake. */
	export const PHONE_ID = 'intake-phone';
</script>

<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import { tick, untrack } from 'svelte';
	import type { Client } from '$api/Client';
	import type { ClientSuggestionField } from '$api/ClientSuggestionField';
	import type { ClientPhone } from '$api/ClientPhone';
	import { errorMessage } from '#lib/api/client.js';
	import { getClient, suggestClients } from '#lib/api/clients.js';
	import { displayName, formatPhone } from '#lib/format/index.js';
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
	import type { IntakeDraft } from './draft.js';

	let {
		draft = $bindable(),
		sources,
		errors,
		onchosen
	}: {
		draft: IntakeDraft;
		/** «Откуда узнали» of the dictionary. */
		sources: string[];
		errors: { contact?: string; phones?: string; client?: string };
		/** A client was chosen: the form goes on to the device. */
		onchosen?: (client: Client) => void;
	} = $props();

	const NAME_ID = 'intake-name';
	const t = ru.intake;

	let chosen = $state.raw<Client | null>(null);
	let chosenError = $state<string | null>(null);
	let addressOpen = $state(untrack(() => draft.address !== ''));

	// The chosen client as the server has them (also for a draft or a prefill that has only the number).
	$effect(() => {
		const id = draft.clientId;
		if (id === null) {
			chosen = null;
			chosenError = null;
			return;
		}
		if (untrack(() => chosen?.id) === id) return;
		let current = true;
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
		return [formatPhone(p.phone), p.note, main ? t.mainPhone : ''].filter(Boolean).join(' · ');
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

	function addPhone() {
		draft.phones.push({ phone: '', note: '' });
		void focus(`intake-phone-${draft.phones.length - 1}`);
	}

	function removePhone(i: number) {
		draft.phones.splice(i, 1);
		void focus(PHONE_ID);
	}
</script>

{#snippet card(c: Client)}
	<div class="head">
		<Avatar name={c.full_name || formatPhone(c.phones[0]?.phone ?? '')} />
		<strong>{displayName(c.full_name) || t.noName}</strong>
	</div>
	{#if c.blacklisted}<Callout tone="danger">{t.blacklisted}</Callout>{/if}
	<div class="phones">
		{#each c.phones as p, i (i)}
			<span class="num">{phoneLine(p, i === 0 && c.phones.length > 1)}</span>
		{/each}
	</div>
	{#if c.source}<p class="muted">{t.sourceLine(c.source)}</p>{/if}
	{#if c.note}<p class="note">{c.note}</p>{/if}
{/snippet}

{#snippet suggestion(c: Client, field: ClientSuggestionField, query: string)}
	{@const row = clientSuggestion(c, field, query)}
	{#each row.primary as part, index (index)}{#if part.match}<mark>{part.text}</mark
			>{:else}{part.text}{/if}{/each}{#if row.detail}{` · ${row.detail}`}{/if}
{/snippet}

<Section title={t.client}>
	{#if draft.clientId !== null}
		<section class="client" aria-label={t.chosen}>
			{#if chosen}
				{@render card(chosen)}
			{:else if chosenError}
				<p class="error">{chosenError}</p>
			{:else}
				<p class="muted">{ru.common.loading}</p>
			{/if}
			{#if errors.client}<p class="error" role="alert">{errors.client}</p>{/if}
			<div class="actions">
				<Button size="sm" variant="ghost" onclick={other}>{t.otherClient}</Button>
			</div>
		</section>
	{:else}
		<div class="grid two">
			<LookupInput
				id={PHONE_ID}
				label={t.phone}
				listLabel={t.found}
				help={ru.help.intake.phone}
				error={errors.contact ?? errors.phones}
				phone
				bind:value={draft.phones[0]!.phone}
				lookup={(q, signal) => suggestClients({ field: 'phone', q }, signal)}
				onpick={choose}
				manualLabel={t.newClient}
				bind:manual={draft.newClient}
				onmanual={() => void focus(NAME_ID)}
			>
				{#snippet option(c, q)}{@render suggestion(c, 'phone', q)}{/snippet}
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
					<PhoneInput id="intake-phone-{i}" label={t.phoneN(i + 1)} bind:value={p.phone} />
					<div class="note-row">
						<TextInput label={t.phoneNoteN(i + 1)} bind:value={p.note} />
						<IconButton label={t.removePhone(i + 1)} icon={X} onclick={() => removePhone(i)} />
					</div>
				</div>
			{/if}
		{/each}
		<div>
			<Button size="sm" variant="ghost" onclick={addPhone}>{t.addPhone}</Button>
		</div>
		<div class="grid two">
			<LookupInput
				id={NAME_ID}
				label={t.fullName}
				listLabel={t.found}
				bind:value={draft.fullName}
				error={errors.contact}
				lookup={(q, signal) => suggestClients({ field: 'name', q }, signal)}
				onpick={choose}
				manualLabel={t.newClient}
				bind:manual={draft.newClient}
			>
				{#snippet option(c, q)}{@render suggestion(c, 'name', q)}{/snippet}
			</LookupInput>
			<Combobox
				label={t.source}
				items={sources.map((value) => ({ value }))}
				bind:value={draft.source}
			/>
		</div>
		{#if addressOpen}
			<TextInput label={t.address} bind:value={draft.address} />
		{:else}
			<div>
				<Button size="sm" variant="ghost" aria-expanded="false" onclick={() => (addressOpen = true)}
					>{t.more}</Button
				>
			</div>
		{/if}
	{/if}
</Section>

<style>
	.grid {
		display: grid;
		gap: var(--space-3);
	}
	.grid.two {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.note-row {
		display: flex;
		align-items: flex-end;
		gap: var(--space-2);
	}
	.note-row > :global(:first-child) {
		flex: 1 1 auto;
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
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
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
