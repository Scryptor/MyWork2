<!-- The photos of an order (spec 6.2, 6.3): thumbnails, «＋» with «Снять камерой» / «Выбрать файлы», drop and
     paste on the block, the viewer for captions and deletion. -->
<script lang="ts">
	import Camera from '@lucide/svelte/icons/camera';
	import Smartphone from '@lucide/svelte/icons/smartphone';
	import Upload from '@lucide/svelte/icons/upload';
	import { untrack } from 'svelte';
	import { display } from '#lib/design/prefs.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import PhotoTicketDialog from '#lib/mobile/PhotoTicketDialog.svelte';
	import AttachmentImage from '#lib/ui/AttachmentImage.svelte';
	import Button from '#lib/ui/Button.svelte';
	import CameraDialog from '#lib/ui/CameraDialog.svelte';
	import type { MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import PhotoStrip from '#lib/ui/PhotoStrip.svelte';
	import PhotoViewer from '#lib/ui/PhotoViewer.svelte';
	import { limitPhotos, MAX_PHOTOS_PER_ADD, type OrderMedia } from './photos.svelte.js';

	let {
		media,
		readonly = false,
		max = null
	}: {
		media: OrderMedia;
		readonly?: boolean;
		/** The most photos there may be (a stock position has three); null: no limit. */
		max?: number | null;
	} = $props();

	let drop = $state<{ open: () => void } | null>(null);
	let viewerOpen = $state(false);
	let viewerIndex = $state(0);
	let cameraOpen = $state(false);
	let phone = $state<PhotoTicketDialog | null>(null);
	/** Pictures taken since the camera was opened: it stops at the limit of one adding. */
	let shots = $state(0);

	$effect(() => {
		if (cameraOpen) untrack(() => (shots = 0));
	});

	/** Room left under `max`: the photos there and those on their way count. */
	const room = $derived(
		max === null
			? Infinity
			: max - media.photos.length - media.pending.filter((p) => p.photo).length
	);

	const previewCount = 4;
	let expandedMedia = $state.raw<OrderMedia | null>(null);
	const expanded = $derived(expandedMedia === media);
	const strip = $derived(
		media.photos.map((a) => ({ id: String(a.id), src: '', alt: a.caption || a.name }))
	);
	const items: MenuItem[] = $derived([
		{ label: ru.media.takeWithCamera, icon: Camera, onselect: () => (cameraOpen = true) },
		...(!display.phone && media.mobileTarget
			? [{ label: ru.intake.takeWithPhone, icon: Smartphone, onselect: () => phone?.show() }]
			: []),
		{ label: ru.media.chooseFiles, icon: Upload, onselect: () => drop?.open() }
	]);

	const addFiles = (files: File[]) => void media.add(limitPhotos(files));
</script>

{#snippet picture(photo: { id: string; alt: string })}
	<AttachmentImage
		id={Number(photo.id)}
		variant="thumb"
		alt={photo.alt}
		missing={media.photos.find((a) => String(a.id) === photo.id)?.missing ?? false}
	/>
{/snippet}

{#snippet strips()}
	<PhotoStrip
		photos={expanded ? strip : strip.slice(0, previewCount)}
		{max}
		label={ru.media.photoSection}
		pending={media.pending.filter((p) => p.photo)}
		image={picture}
		addItems={readonly ? undefined : items}
		onopen={(id) => {
			viewerIndex = Math.max(
				0,
				strip.findIndex((p) => p.id === id)
			);
			viewerOpen = true;
		}}
		onremove={readonly ? undefined : (id) => void media.remove(Number(id))}
	/>
{/snippet}

{#if readonly}
	{@render strips()}
{:else}
	<FileDrop
		bind:this={drop}
		accept="image/*"
		label={ru.media.photoZone}
		showChoose={false}
		onfiles={addFiles}
	>
		{@render strips()}
	</FileDrop>
	<CameraDialog
		bind:open={cameraOpen}
		max={Math.max(0, Math.min(MAX_PHOTOS_PER_ADD - shots, room))}
		oncapture={(file) => {
			shots += 1;
			void media.add([file]);
		}}
	/>
	{#if media.mobileTarget}
		{#key media}
			<PhotoTicketDialog bind:this={phone} {media} />
		{/key}
	{/if}
{/if}
{#if strip.length > previewCount}
	<div>
		<Button
			size="sm"
			aria-expanded={expanded}
			onclick={() => (expandedMedia = expanded ? null : media)}
		>
			{expanded ? ru.media.foldPhotos : ru.media.allPhotos(strip.length)}
		</Button>
	</div>
{/if}
{#if media.error}
	<p class="error" role="alert">
		{ru.media.loadFailed}
		<Button size="sm" onclick={() => void media.reload()}>{ru.common.retry}</Button>
	</p>
{/if}

<PhotoViewer
	photos={media.photos}
	bind:index={viewerIndex}
	bind:open={viewerOpen}
	{readonly}
	oncaption={(id, text) => void media.caption(id, text)}
	ondelete={(id) => void media.remove(id)}
/>

<style>
	.error {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
		color: var(--danger-text);
		font-size: var(--text-sm);
	}
</style>
