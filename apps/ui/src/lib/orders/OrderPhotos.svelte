<!-- The photos of an order (spec 6.2, 6.3): thumbnails, «＋» with «Снять камерой» / «Выбрать файлы», drop and
     paste on the block, the viewer for captions and deletion. -->
<script lang="ts">
	import Camera from '@lucide/svelte/icons/camera';
	import Images from '@lucide/svelte/icons/images';
	import Smartphone from '@lucide/svelte/icons/smartphone';
	import Upload from '@lucide/svelte/icons/upload';
	import { untrack } from 'svelte';
	import { display } from '#lib/design/prefs.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import PhotoTicketDialog from '#lib/mobile/PhotoTicketDialog.svelte';
	import AttachmentImage from '#lib/ui/AttachmentImage.svelte';
	import Button from '#lib/ui/Button.svelte';
	import CameraDialog from '#lib/ui/CameraDialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import type { MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import Section from '#lib/ui/Section.svelte';
	import PhotoStrip from '#lib/ui/PhotoStrip.svelte';
	import PhotoViewer from '#lib/ui/PhotoViewer.svelte';
	import { limitPhotos, MAX_PHOTOS_PER_ADD, type OrderMedia } from './photos.svelte.js';

	let {
		media,
		panel = false,
		card = false,
		readonly = false,
		max = null
	}: {
		media: OrderMedia;
		panel?: boolean;
		card?: boolean;
		readonly?: boolean;
		/** The most photos there may be (a stock position has three); null: no limit. */
		max?: number | null;
	} = $props();

	let drop = $state<{ open: () => void } | null>(null);
	let viewerOpen = $state(false);
	let viewerIndex = $state(0);
	let camera = $state<CameraDialog | null>(null);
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
	const pending = $derived(media.pending.filter((p) => p.photo));
	const count = $derived(media.photos.length + pending.length);
	let visible = $derived(!!media.error || count > 0);
	const summary = $derived(
		media.error ? ru.media.loadFailed : media.loading && !count ? ru.common.loading : String(count)
	);
	let expandedMedia = $state.raw<OrderMedia | null>(null);
	const expanded = $derived(expandedMedia === media);
	const strip = $derived(
		media.photos.map((a) => ({ id: String(a.id), src: '', alt: a.caption || a.name }))
	);
	const items: MenuItem[] = $derived([
		{ label: ru.media.takeWithCamera, icon: Camera, onselect: () => camera?.show() },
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
		hideLabel={panel || card}
		showAddLabel={card && !count}
		{pending}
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

{#snippet gallery()}
	{#if panel}
		<Disclosure title={ru.media.photoSection} icon={Images} meta={summary} bind:expanded={visible}>
			{@render strips()}
			{@render extras()}
		</Disclosure>
	{:else if card}
		<Section title={ru.card.photos} icon={Images} region>
			{#if readonly && !count && !media.error}
				<p class="empty">{media.loading ? ru.common.loading : ru.media.noPhotos}</p>
			{:else}
				{@render strips()}
			{/if}
			{@render extras()}
		</Section>
	{:else}
		{@render strips()}
	{/if}
{/snippet}

{#if readonly}
	{@render gallery()}
{:else}
	<FileDrop
		bind:this={drop}
		label={ru.media.photoZone}
		frameless={panel || card}
		showChoose={false}
		onfiles={addFiles}
	>
		{@render gallery()}
	</FileDrop>
	{#key media}
		<CameraDialog
			bind:this={camera}
			bind:open={cameraOpen}
			max={Math.max(0, Math.min(MAX_PHOTOS_PER_ADD - shots, room))}
			oncapture={(file) => {
				if (cameraOpen) shots += 1;
				void media.add([file]);
			}}
		/>
	{/key}
	{#if media.mobileTarget}
		{#key media}
			<PhotoTicketDialog bind:this={phone} {media} />
		{/key}
	{/if}
{/if}
{#snippet extras()}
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
{/snippet}
{#if !panel && !card}{@render extras()}{/if}

<PhotoViewer
	photos={media.photos}
	bind:index={viewerIndex}
	bind:open={viewerOpen}
	{readonly}
	oncaption={(id, text) => media.caption(id, text)}
	ondelete={(id) => void media.remove(id)}
/>

<style>
	.empty {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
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
