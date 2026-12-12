<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import { onDestroy, untrack } from 'svelte';
	import type { Attachment } from '$api/Attachment';
	import { downloadAttachment } from '#lib/api/attachments.js';
	import { errorMessage } from '#lib/api/client.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { createClientMedia } from '#lib/orders/photos.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import FileList from '#lib/ui/FileList.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	let { clientId, readonly }: { clientId: number; readonly: boolean } = $props();

	// Панель создаёт новый компонент для каждой карточки. Загрузки остаются у своего клиента.
	const media = untrack(() => createClientMedia(clientId));
	onDestroy(media.detach);

	let drop = $state<ReturnType<typeof FileDrop>>();
	let editing = $state.raw<Attachment | null>(null);
	let open = $state(false);
	let caption = $state('');
	let saving = $state(false);

	function edit(file: Attachment) {
		editing = file;
		caption = file.caption;
		open = true;
	}

	async function save() {
		if (!editing || !open || saving || readonly) return;
		saving = true;
		if (caption.trim() === editing.caption || (await media.caption(editing.id, caption)))
			open = false;
		saving = false;
	}

	$effect(() => {
		if (open) return submitShortcut(() => void save());
	});

	async function download(file: Attachment) {
		try {
			await downloadAttachment(file);
		} catch (e) {
			toast.show({ message: errorMessage(e), tone: 'danger' });
		}
	}
</script>

{#snippet list()}
	{#if media.error}
		<Callout tone="danger" title={ru.media.loadFailed}>
			{media.error}
			{#snippet actions()}
				<Button size="sm" onclick={() => void media.reload()}>{ru.common.retry}</Button>
			{/snippet}
		</Callout>
	{:else if media.loading}
		<Skeleton height="2.5rem" />
	{:else if !media.files.length && !media.pending.length}
		<p class="hint">{readonly ? ru.media.noFiles : ru.client.filesDrop}</p>
	{/if}
	{#each media.pending as pending (pending.id)}
		<p class="hint" role="status">{pending.name} · {ru.media.uploading}</p>
	{/each}
	{#if media.files.length}
		<FileList
			files={media.files}
			{readonly}
			oncaption={edit}
			ondownload={download}
			ondelete={(file) => void media.remove(file.id)}
		/>
	{/if}
{/snippet}

<Section title={ru.client.files} help={ru.client.filesHint} region>
	{#snippet actions()}
		{#if !readonly}
			<Button size="sm" icon={Plus} onclick={() => drop?.open()}>{ru.media.addFile}</Button>
		{/if}
	{/snippet}
	{#if readonly}
		{@render list()}
	{:else}
		<FileDrop
			bind:this={drop}
			label={ru.client.files}
			accept=""
			showChoose={false}
			onfiles={(files) => void media.add(files)}
		>
			{@render list()}
		</FileDrop>
	{/if}
</Section>

<Dialog bind:open title={ru.client.fileCaption} size="sm" dismissible={!saving}>
	<p class="hint">{editing?.name}</p>
	<TextInput
		bind:value={caption}
		label={ru.media.caption}
		maxlength={500}
		autofocus
		disabled={saving}
		onenter={() => void save()}
	/>
	{#snippet footer()}
		<Button disabled={saving} onclick={() => (open = false)}>{ru.common.cancel}</Button>
		<Button variant="primary" busy={saving} shortcut="Mod+Enter" onclick={() => void save()}
			>{ru.orders.save}</Button
		>
	{/snippet}
</Dialog>

<style>
	.hint {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
</style>
