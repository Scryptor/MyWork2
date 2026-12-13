<script lang="ts">
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import CloudUpload from '@lucide/svelte/icons/cloud-upload';
	import FolderOpen from '@lucide/svelte/icons/folder-open';
	import FolderPlus from '@lucide/svelte/icons/folder-plus';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import Upload from '@lucide/svelte/icons/upload';
	import X from '@lucide/svelte/icons/x';
	import { onDestroy, untrack } from 'svelte';
	import type { OrderFile } from '$api/OrderFile';
	import { downloadAttachment, downloadOrderFile, previewOrderFile } from '#lib/api/attachments.js';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { sessionEpoch } from '#lib/app/session-reset.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatBytes } from '#lib/format/bytes.js';
	import { ru } from '#lib/i18n/ru.js';
	import { openOrderFile, openWorkFolder } from '#lib/platform/app.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import FileList from '#lib/ui/FileList.svelte';
	import FilePreview, { previewType } from '#lib/ui/FilePreview.svelte';
	import FolderList from '#lib/ui/FolderList.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { createOrderMedia, type OrderMedia } from './photos.svelte.js';
	import { openOrderFiles, type OrderFolder } from './work-files.svelte.js';

	let {
		orderId,
		media,
		shared,
		readonly,
		dialog = false,
		local = false,
		path = $bindable(''),
		onrefresh
	}: {
		orderId: number;
		media?: OrderMedia;
		shared?: OrderFolder;
		readonly: boolean;
		dialog?: boolean;
		local?: boolean;
		path?: string;
		onrefresh?: () => void;
	} = $props();

	// Экземпляр живёт до смены заказа. Вкладка и диалог используют общую очередь.
	const ownFolder = untrack(() => (shared ? null : openOrderFiles(orderId)));
	const folder = untrack(() => shared ?? ownFolder!);
	const ownMedia = untrack(() => (media ? null : createOrderMedia(orderId)));
	const attachments = $derived(media ?? ownMedia!);
	onDestroy(() => {
		ownFolder?.detach();
		ownMedia?.detach();
	});
	const t = ru.folders;
	const parts = $derived(path ? path.split('/') : []);
	const files = $derived(
		folder.files.filter(
			(file) => file.name.slice(0, Math.max(0, file.name.lastIndexOf('/'))) === path
		)
	);
	let drop = $state<ReturnType<typeof FileDrop>>();
	let deleting = $state.raw<OrderFile | null>(null);
	let confirming = $state(false);
	let creating = $state(false);
	let name = $state('');
	let error = $state('');
	let saving = $state(false);
	let opening = $state(false);
	let openingFile = $state('');
	let preview = $state.raw<{ path: string; type: string } | null>(null);

	function fileAction(file: OrderFile) {
		const path = file.name;
		const type = previewType(path);
		if (type) return { label: t.preview, run: () => (preview = { path, type }) };
		if (isTauri() && /\.(pdf|brd)$/i.test(path)) {
			return { label: t.openFile, busy: openingFile === path, run: () => openExternal(path) };
		}
	}

	async function openExternal(name: string) {
		const epoch = sessionEpoch();
		openingFile = name;
		try {
			await openOrderFile(folder.id, name);
		} catch (e) {
			if (epoch !== sessionEpoch()) return;
			const message = e instanceof Error && !(e instanceof ApiError) ? e.message : errorReason(e);
			toast.show({ message, tone: 'danger' });
		} finally {
			if (openingFile === name) openingFile = '';
		}
	}

	// После удаления открытой папки через Проводник показываем корень заказа.
	$effect(() => {
		if (
			path &&
			!folder.loading &&
			!folder.error &&
			!folder.files.some((file) => file.directory && file.name === path)
		)
			path = '';
	});
	$effect(() => {
		if (creating) return submitShortcut(() => void create());
	});

	async function create() {
		if (saving || !creating || readonly) return;
		const value = name.trim();
		if (!value || value === '.' || value === '..' || /[\\/]/.test(value)) {
			error = t.invalidName;
			return;
		}
		saving = true;
		try {
			await folder.create(path ? `${path}/${value}` : value);
			creating = false;
		} catch (e) {
			error = errorReason(e);
		} finally {
			saving = false;
		}
	}

	async function openLocal() {
		opening = true;
		try {
			if (!(await openWorkFolder(folder.id, path)))
				toast.show({ message: t.loadFailed, tone: 'danger' });
		} catch (e) {
			toast.show({ message: e instanceof Error ? e.message : t.loadFailed, tone: 'danger' });
		} finally {
			opening = false;
		}
	}

	function download(task: Promise<void>) {
		void task.catch((e) => toast.show({ message: errorReason(e), tone: 'danger' }));
	}

	function refresh() {
		void folder.reload();
		onrefresh?.();
	}
</script>

<section class="folder" class:dialog aria-label={t.content}>
	<div class="bar">
		{#if dialog || path}
			<nav aria-label={t.breadcrumbs}>
				{#if !path}
					<strong>{t.child(folder.id)}</strong>
				{:else}
					<button type="button" class="link" onclick={() => (path = '')}
						>{t.child(folder.id)}</button
					>
					{#each parts as part, index (index)}
						<ChevronRight size={14} aria-hidden="true" />
						{#if index === parts.length - 1}<strong>{part}</strong>
						{:else}<button
								type="button"
								class="link"
								onclick={() => (path = parts.slice(0, index + 1).join('/'))}>{part}</button
							>
						{/if}
					{/each}
				{/if}
			</nav>
		{/if}
		<div class="actions">
			<IconButton label={t.refresh} icon={RefreshCw} disabled={folder.loading} onclick={refresh} />
			{#if local && !readonly}
				<IconButton label={t.system} icon={FolderOpen} disabled={opening} onclick={openLocal} />
			{/if}
			{#if !readonly}
				<Button
					size={dialog ? 'md' : 'sm'}
					icon={FolderPlus}
					onclick={() => {
						name = '';
						error = '';
						creating = true;
					}}>{t.newFolder}</Button
				>
				<Button
					variant={dialog ? 'primary' : 'secondary'}
					size={dialog ? 'md' : 'sm'}
					icon={Upload}
					onclick={() => drop?.open()}>{t.add}</Button
				>
			{/if}
		</div>
	</div>
	{#if folder.error}
		<Callout tone="danger" title={t.loadFailed}>{folder.error}</Callout>
	{/if}
	{#if files.length}
		<FolderList
			{files}
			{fileAction}
			onopen={(directory) => (path = directory)}
			ondownload={(name) => download(downloadOrderFile(folder.id, name))}
			ondelete={readonly
				? undefined
				: (file) => {
						deleting = file;
						confirming = true;
					}}
		/>
	{:else if !folder.pending.length && !folder.error && (path || !attachments.files.length)}
		<p class="hint">
			{folder.loading || attachments.loading ? ru.common.loading : ru.media.noFiles}
		</p>
	{/if}
	{#each folder.pending as job, i (job)}
		<div class="transfer">
			<span role="status"
				>{job.path ? job.path + '/' : ''}{job.file.name} · {formatBytes(job.file.size)} · {i === 0
					? ru.media.uploading
					: t.waiting}</span
			>
			<IconButton
				size="sm"
				label={t.cancel(job.file.name)}
				icon={X}
				onclick={() => folder.cancel(job)}
			/>
		</div>
	{/each}
	{#if !readonly}
		<FileDrop
			bind:this={drop}
			accept=""
			label={t.order}
			paste={dialog}
			showChoose={false}
			onfiles={(files) => folder.add(files, path)}
		>
			<p class="hint zone"><CloudUpload size={18} aria-hidden="true" />{t.drop}</p>
		</FileDrop>
	{/if}
	{#if !dialog}<p class="hint">{t.backup}</p>{/if}
	{#if !path && attachments.files.length}
		<h4 class="label-caps">{t.previous}</h4>
		<FileList
			files={attachments.files}
			{readonly}
			ondownload={(file) => download(downloadAttachment(file))}
			ondelete={(file) => void attachments.remove(file.id)}
		/>
	{:else if !path && attachments.error}
		<Callout tone="danger" title={ru.media.loadFailed}>
			{attachments.error}
			{#snippet actions()}
				<Button size="sm" onclick={() => void attachments.reload()}>{ru.common.retry}</Button>
			{/snippet}
		</Callout>
	{/if}
</section>

{#if preview}
	{@const { path: file, type } = preview}
	<FilePreview
		bind:open={() => preview !== null, (v) => !v && (preview = null)}
		name={file.slice(file.lastIndexOf('/') + 1)}
		{type}
		load={(signal) => previewOrderFile(folder.id, file, signal)}
		ondownload={() => download(downloadOrderFile(folder.id, file))}
	/>
{/if}

<Dialog bind:open={creating} title={t.newFolder} size="sm" dismissible={!saving}>
	<TextInput
		label={t.directoryName}
		bind:value={name}
		{error}
		autofocus
		disabled={saving}
		maxlength={255}
		oninput={() => (error = '')}
		onenter={() => void create()}
	/>
	{#snippet footer()}
		<Button disabled={saving} onclick={() => (creating = false)}>{ru.common.cancel}</Button>
		<Button variant="primary" busy={saving} shortcut="Mod+Enter" onclick={create}>{t.create}</Button
		>
	{/snippet}
</Dialog>

{#if deleting}
	{@const entry = deleting}
	<ConfirmDialog
		bind:open={confirming}
		title={entry.directory ? t.removeFolder : t.deleteTitle}
		description={entry.directory
			? t.removeFolderHint(folder.id, entry.name)
			: t.deleteHint(folder.id, entry.name)}
		confirmLabel={t.remove}
		onconfirm={() => folder.remove(entry.name)}
	/>
{/if}

<style>
	.folder {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.dialog {
		gap: var(--space-4);
	}
	.bar,
	.transfer,
	.actions,
	nav,
	.zone {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.bar,
	.actions,
	nav {
		flex-wrap: wrap;
		min-width: 0;
	}
	.bar,
	.transfer {
		justify-content: space-between;
	}
	.actions {
		gap: var(--space-1);
	}
	.dialog .actions {
		margin-inline-start: auto;
		gap: var(--space-2);
	}
	nav {
		overflow-wrap: anywhere;
		gap: var(--space-1);
		color: var(--text-3);
	}
	strong {
		color: var(--text);
		font-weight: 600;
	}
	.link {
		overflow-wrap: anywhere;
		color: var(--accent-text);
		font: inherit;
		border: 0;
		background: transparent;
		cursor: pointer;
		padding: 0;
	}
	.link:hover {
		text-decoration: underline;
	}
	.zone {
		justify-content: center;
	}
	.dialog .zone {
		min-height: var(--control-md);
		font-size: var(--text-md);
	}
	h4,
	.hint {
		margin: 0;
	}
	.hint,
	.transfer {
		color: var(--text-3);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
</style>
