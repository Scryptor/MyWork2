<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import type { Client } from '$api/Client';
	import ClientFields from '#lib/clients/ClientFields.svelte';
	import {
		clientFieldErrors,
		closeClientEditor,
		createClientEditor
	} from '#lib/clients/editor.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import SaveIndicator from '#lib/orders/SaveIndicator.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';

	let {
		client,
		sources,
		defaultCountry,
		onaddphone,
		readonly,
		onchanged,
		onclose
	}: {
		client: Client;
		sources: string[];
		defaultCountry?: string;
		onaddphone?: () => void;
		readonly: boolean;
		onchanged: (client: Client) => void;
		onclose: () => void;
	} = $props();

	const t = ru.intake;
	const editor = createClientEditor(
		untrack(() => client),
		{ emit: (saved) => onchanged(saved) }
	);
	let fields = $state<ReturnType<typeof ClientFields> | null>(null);
	let closing = $state(false);
	let discountInvalid = $state(false);

	function finishFields() {
		// Неверная скидка остаётся в поле и не попадает в очередь автосохранения.
		return !!fields?.finishPhones() && !discountInvalid;
	}

	async function close() {
		// Ctrl/⌘+Enter не снимает фокус. Завершаем номер до блокировки полей.
		if (closing || !finishFields()) return;
		closing = true;
		if (await editor.flush()) onclose();
		else closing = false;
	}

	leaveGuard({
		editor: () => editor,
		unsaved: () => editor.unsaved || discountInvalid || !!fields?.hasPhoneEdit(true),
		saved: async () => finishFields() && editor.flush()
	});
	$effect(() => submitShortcut(() => void close()));
	onDestroy(() => closeClientEditor(editor));
</script>

<Dialog
	bind:open={() => true, (v) => !v && void close()}
	title={t.editClient}
	description={t.clientAutosave}
	size="lg"
	dismissible={!closing}
>
	<ClientFields
		bind:this={fields}
		bind:discountInvalid
		focusName
		{defaultCountry}
		{onaddphone}
		client={editor.client}
		autosave={editor.autosave}
		{sources}
		errors={clientFieldErrors(editor.autosave.error)}
		readonly={readonly || closing}
		conflicts={editor.conflicts}
		flashed={editor.flashed}
		onkeep={(f) => editor.keep(f)}
		ontake={(f) => editor.take(f)}
		onflashend={(f) => editor.endFlash(f)}
	/>
	{#snippet footer()}
		<div class="status">
			{ru.client.number(editor.client.id)}
			<SaveIndicator {editor} />
		</div>
		{#if editor.saveState === 'error' && !editor.lost}
			<Button variant="ghost" onclick={() => editor.drop()}>{ru.save.drop}</Button>
		{/if}
		<Button variant="primary" busy={closing} onclick={close}>{t.backToIntake}</Button>
	{/snippet}
</Dialog>

<style>
	.status {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1);
		font-size: var(--text-sm);
		color: var(--text-2);
		margin-inline-end: auto;
	}
</style>
