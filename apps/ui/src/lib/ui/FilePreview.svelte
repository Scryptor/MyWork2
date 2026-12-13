<script module lang="ts">
	const formats: Record<string, string> = {
		jpg: 'image/jpeg',
		jpeg: 'image/jpeg',
		png: 'image/png',
		webp: 'image/webp',
		gif: 'image/gif',
		bmp: 'image/bmp'
	};

	export function previewType(name: string) {
		const ext = /\.([a-z]+)$/i.exec(name)?.[1]?.toLowerCase();
		return ext && Object.hasOwn(formats, ext) ? formats[ext] : undefined;
	}
</script>

<script lang="ts">
	import Download from '@lucide/svelte/icons/download';
	import Maximize from '@lucide/svelte/icons/maximize';
	import ZoomIn from '@lucide/svelte/icons/zoom-in';
	import ZoomOut from '@lucide/svelte/icons/zoom-out';
	import { attachmentUrl } from '#lib/api/attachments.js';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { onSessionReset } from '#lib/app/session-reset.js';
	import { ru } from '#lib/i18n/ru.js';
	import Callout from './Callout.svelte';
	import Dialog from './Dialog.svelte';
	import IconButton from './IconButton.svelte';
	import Spinner from './Spinner.svelte';

	let {
		open = $bindable(false),
		name,
		type,
		load,
		ondownload
	}: {
		open: boolean;
		name: string;
		type: string;
		load: (signal: AbortSignal) => Promise<Blob>;
		ondownload: () => void;
	} = $props();

	const t = ru.folders;
	const levels = [1, 1.5, 2, 3, 4, 6, 8];
	let level = $state(0);
	const zoom = $derived(levels[level]!);
	let src = $state('');
	let error = $state('');
	let pending = $state(false);
	let width = $state(0);
	let height = $state(0);
	let imageWidth = $state(0);
	let imageHeight = $state(0);
	const fit = $derived(
		imageWidth && imageHeight ? Math.min(width / imageWidth, height / imageHeight) : 1
	);

	$effect(() => {
		if (!open) return;
		const controller = new AbortController();
		const { signal } = controller;
		const unsubscribe = onSessionReset(() => {
			open = false;
		});
		let url = '';
		level = 0;
		error = '';
		pending = true;
		const mime = type;
		load(signal)
			.then((blob) => {
				if (signal.aborted) return;
				url = attachmentUrl(blob.slice(0, blob.size, mime));
				src = url;
			})
			.catch((e) => {
				if (!signal.aborted) error = e instanceof ApiError ? errorReason(e) : t.previewFailed;
			});
		return () => {
			unsubscribe();
			controller.abort();
			if (url) URL.revokeObjectURL(url);
			src = '';
		};
	});
</script>

<Dialog bind:open title={name} size="xl">
	<div class="preview">
		<!-- Область просмотра получает фокус для прокрутки клавишами. -->
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div
			class="stage"
			role="region"
			aria-label={t.preview}
			tabindex="0"
			bind:clientWidth={width}
			bind:clientHeight={height}
		>
			{#if error}
				<Callout tone="danger">{error}</Callout>
			{:else if src}
				<img
					{src}
					alt={name}
					bind:naturalWidth={imageWidth}
					bind:naturalHeight={imageHeight}
					style:width={imageWidth ? imageWidth * fit * zoom + 'px' : undefined}
					onload={() => (pending = false)}
					onerror={() => (error = t.previewFailed)}
				/>
			{/if}
		</div>
		<div class="tools">
			{#if !error}
				<div class="group">
					<IconButton
						label={t.zoomOut}
						icon={ZoomOut}
						disabled={level === 0}
						onclick={() => level--}
					/>
					<IconButton
						label={t.fit}
						icon={Maximize}
						disabled={level === 0}
						onclick={() => (level = 0)}
					/>
					<IconButton
						label={t.zoomIn}
						icon={ZoomIn}
						disabled={level === levels.length - 1}
						onclick={() => level++}
					/>
				</div>
			{/if}
			<IconButton label={ru.media.download} icon={Download} onclick={ondownload} />
		</div>
		{#if pending && !error}<div class="loading"><Spinner /></div>{/if}
	</div>
</Dialog>

<style>
	:global(.mw-dialog.xl):has(.preview) {
		width: calc(100% - 2 * var(--space-4));
		height: calc(100% - 2 * var(--space-4));
		max-height: none;
	}
	:global(.mw-dialog.phone):has(.preview) {
		width: 100%;
		height: 100%;
	}
	:global(.mw-dialog):has(.preview) :global(.mw-dialog-title) {
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
		display: block;
	}
	.preview {
		position: relative;
		display: flex;
		flex-direction: column;
		height: 100%;
	}
	.tools,
	.group {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: var(--space-1);
	}
	.tools {
		flex-wrap: wrap;
		padding: var(--space-1);
		border-top: 1px solid var(--border);
	}
	.group {
		border-inline-end: 1px solid var(--border);
		padding-inline-end: var(--space-1);
	}
	.stage {
		flex: 1;
		display: flex;
		overflow: auto;
		background: var(--surface-3);
	}
	.stage > img {
		margin: auto;
		flex: none;
		max-width: none;
	}
	.stage > :global(.callout) {
		margin: auto;
	}
	.loading {
		position: absolute;
		top: 50%;
		left: 50%;
		translate: -50% -50%;
	}
</style>
