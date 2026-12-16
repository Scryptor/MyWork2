<!-- «Фото» of the intake (spec 6.5): the computer's camera and files, also dropped or pasted. They go to
     the draft on the server at once, ten at most, and become the order's photos with «Принять». -->
<script lang="ts" module>
	/** Photos of one intake: the server keeps no more in a draft. */
	export const MAX_INTAKE_PHOTOS = 10;
</script>

<script lang="ts">
	import Card from '#lib/ui/Card.svelte';
	import Camera from '@lucide/svelte/icons/camera';
	import Smartphone from '@lucide/svelte/icons/smartphone';
	import Upload from '@lucide/svelte/icons/upload';
	import { display } from '#lib/design/prefs.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import PhotoTicketDialog from '#lib/mobile/PhotoTicketDialog.svelte';
	import { limitPhotos, type Media } from '#lib/orders/photos.svelte.js';
	import AttachmentImage from '#lib/ui/AttachmentImage.svelte';
	import Button from '#lib/ui/Button.svelte';
	import CameraDialog from '#lib/ui/CameraDialog.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import Kbd from '#lib/ui/Kbd.svelte';
	import PhotoStrip from '#lib/ui/PhotoStrip.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import PhotoViewer from '#lib/ui/PhotoViewer.svelte';
	import Section from '#lib/ui/Section.svelte';

	let {
		media,
		used = [],
		locked = false,
		reason = null,
		onadd
	}: {
		/** The photos of the draft (`createDraftMedia`). */
		media: Media;
		/**
		 * Nothing is added or removed: the order is on its way, or may already be there — then its photos
		 * are what the draft had, and `reason` says why.
		 */
		used?: number[];
		locked?: boolean;
		reason?: 'accepted' | 'unanswered' | null;
		/** Photos are on their way to the draft: it is worth keeping now. */
		onadd?: () => void;
	} = $props();

	const t = ru.intake;

	let drop = $state<{ open: () => void } | null>(null);
	let camera = $state<CameraDialog | null>(null);
	let cameraOpen = $state(false);
	let phone = $state<PhotoTicketDialog | null>(null);
	let viewerOpen = $state(false);
	let viewerIndex = $state(0);

	const waiting = $derived(media.pending.filter((p) => p.photo));
	/** Room left in the draft: the photos there and those on their way count. */
	const room = $derived(Math.max(0, MAX_INTAKE_PHOTOS - media.photos.length - waiting.length));
	const strip = $derived(
		media.photos.map((a) => ({ id: String(a.id), src: '', alt: a.caption || a.name }))
	);

	// «Принять» takes the photos the draft has: the camera does not go on shooting meanwhile.
	$effect(() => {
		if (locked) cameraOpen = false;
	});

	function add(files: File[]) {
		if (locked) return;
		const fit = limitPhotos(files, room, t.photoLimit);
		if (fit.length === 0) return;
		onadd?.();
		void media.add(fit);
	}
	function remove(id: number) {
		if (used.includes(id))
			toast.show({ message: 'Сначала уберите фрагменты этого фото из чек-листа', tone: 'danger' });
		else void media.remove(id);
	}
</script>

{#snippet picture(photo: { id: string; alt: string })}
	<AttachmentImage
		id={Number(photo.id)}
		variant="thumb"
		alt={photo.alt}
		missing={media.photos.find((a) => String(a.id) === photo.id)?.missing ?? false}
	/>
{/snippet}

<Card padding="sm">
	<Section title={ru.media.photos} icon={Camera} region>
		{#snippet actions()}<span class="hint num"
				>{strip.length} {ru.media.of} {MAX_INTAKE_PHOTOS}</span
			>{/snippet}
		<FileDrop
			bind:this={drop}
			accept="image/*"
			label={ru.media.photoZone}
			frameless
			showChoose={false}
			disabled={locked}
			onfiles={add}
		>
			{#if strip.length || waiting.length}
				<PhotoStrip
					photos={strip}
					max={null}
					hideLabel
					pending={waiting}
					image={picture}
					onopen={(id) => {
						viewerIndex = Math.max(
							0,
							strip.findIndex((p) => p.id === id)
						);
						viewerOpen = true;
					}}
					onremove={locked ? undefined : (id) => remove(Number(id))}
				/>
			{/if}
			<div class="actions">
				<Button
					size="sm"
					icon={Camera}
					disabled={locked || room === 0}
					onclick={() => camera?.show()}>{ru.media.takeWithCamera}</Button
				>
				<Button size="sm" icon={Upload} disabled={locked || room === 0} onclick={() => drop?.open()}
					>{ru.media.chooseFiles}</Button
				>
				{#if !display.phone}
					<Button
						size="sm"
						variant="ghost"
						icon={Smartphone}
						disabled={locked || room === 0}
						onclick={() => {
							onadd?.();
							phone?.show();
						}}>{t.takeWithPhone}</Button
					>
				{/if}
				{#if reason === 'accepted'}
					<span class="hint" role="status">{t.photosAccepted}</span>
				{:else if reason === 'unanswered'}
					<span class="hint" role="status">{t.photosUnanswered}</span>
				{:else if !locked && !display.phone}
					<span class="hint">{ru.media.dropHint} <Kbd shortcut="Mod+V" /></span>
				{/if}
			</div>
		</FileDrop>
		{#if media.error}
			<p class="error" role="alert">
				{ru.media.loadFailed}
				<Button size="sm" onclick={() => void media.reload()}>{ru.common.retry}</Button>
			</p>
		{/if}
	</Section>
</Card>

{#key media}
	<CameraDialog
		bind:this={camera}
		bind:open={cameraOpen}
		max={room}
		oncapture={(file) => add([file])}
	/>
{/key}

<PhotoViewer
	photos={media.photos}
	bind:index={viewerIndex}
	bind:open={viewerOpen}
	readonly={locked}
	oncaption={(id, text) => void media.caption(id, text)}
	ondelete={remove}
/>

{#if !locked}
	{#key media}
		<PhotoTicketDialog bind:this={phone} {media} />
	{/key}
{/if}

<style>
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.hint {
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
