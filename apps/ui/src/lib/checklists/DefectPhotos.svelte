<script lang="ts">
	import type { ChecklistPhoto } from '$api/ChecklistPhoto';
	import type { Media } from '#lib/orders/photos.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Camera from '@lucide/svelte/icons/camera';
	import Upload from '@lucide/svelte/icons/upload';
	import Crop from '@lucide/svelte/icons/crop';
	import X from '@lucide/svelte/icons/x';
	import AttachmentImage from '#lib/ui/AttachmentImage.svelte';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import CameraDialog from '#lib/ui/CameraDialog.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import CropPhoto from './CropPhoto.svelte';
	import { whole } from './inspection.js';

	let {
		uploadsBlocked,
		photos,
		media,
		readonly,
		onchange,
		onadd
	}: {
		photos: ChecklistPhoto[];
		media: Media;
		uploadsBlocked?: string;
		readonly: boolean;
		onchange: (next: ChecklistPhoto[]) => void;
		onadd?: () => void;
	} = $props();
	let block: HTMLDivElement | undefined;
	let drop = $state<FileDrop>();
	let camera = $state<CameraDialog>();
	let cameraOpen = $state(false);
	let uploading = $state(false);
	let edit = $state.raw<{ index: number; photo: ChecklistPhoto } | null>(null);
	const full = $derived(photos.length >= 12);
	const gallery = $derived(media.photos.filter((p) => !p.missing));
	const original = (id: number) => gallery.find((p) => p.id === id);
	$effect(() => {
		if (edit && (readonly || !original(edit.photo.attachment_id))) edit = null;
	});
	function select(id: number) {
		if (readonly || full || !original(id)) return;
		edit = { index: photos.length, photo: { attachment_id: id, ...whole, description: '' } };
	}
	function choosePhoto() {
		cameraOpen = false;
		drop?.open();
	}
	async function upload(files: File[]) {
		const file = files[0];
		if (!file || uploading || full || readonly || uploadsBlocked) return;
		const owner = media;
		uploading = true;
		onadd?.();
		try {
			const added = await owner.addPhoto(file);
			// Если уже открыто другое окно, снимок можно выбрать в галерее после возврата.
			if (added && !edit && owner === media && block && layers.takesInput(block)) select(added.id);
		} finally {
			uploading = false;
		}
	}
	function apply(photo: ChecklistPhoto) {
		if (!edit || readonly || !original(photo.attachment_id)) return;
		const next = [...photos];
		next[edit.index] = photo;
		onchange(next);
		edit = null;
	}
</script>

{#snippet uploadButton(variant: 'primary' | 'secondary')}
	<Button icon={Upload} {variant} busy={uploading} disabled={full} onclick={choosePhoto}>
		Загрузить фото
	</Button>
{/snippet}

<div class="block" bind:this={block}>
	{#if !readonly}
		{#if uploadsBlocked}<p>{uploadsBlocked}</p>{:else}<FileDrop
				bind:this={drop}
				label="Фото дефекта"
				showChoose={false}
				multiple={false}
				disabled={uploading || full}
				onfiles={upload}
			>
				<div class="buttons">
					{@render uploadButton('secondary')}
					<Button icon={Camera} disabled={full || uploading} onclick={() => camera?.show()}
						>Снять камерой</Button
					>
				</div>
				<p>
					{full
						? 'В чек-листе уже 12 фрагментов. Уберите один, чтобы добавить новый.'
						: 'Снимок останется в заказе. На дополнительном листе будет только выбранный фрагмент с описанием.'}
				</p>
			</FileDrop>
			<CameraDialog
				bind:this={camera}
				bind:open={cameraOpen}
				max={1}
				oncapture={(file) => {
					cameraOpen = false;
					void upload([file]);
				}}
			>
				{#snippet errorAction()}{@render uploadButton('primary')}{/snippet}
			</CameraDialog>
		{/if}
	{/if}
	{#if media.loading}
		<p>{ru.common.loading}</p>
	{:else if media.error || photos.some((p) => !original(p.attachment_id))}
		<p role="alert">
			{media.error ? ru.media.loadFailed : 'В галерее нет части снимков чек-листа.'}
			<Button size="sm" onclick={() => void media.reload()}
				>{media.error ? ru.common.retry : 'Обновить фото'}</Button
			>
		</p>
	{/if}
	{#if !readonly && gallery.length}
		<strong>Выбрать из фото заказа</strong>
		<div class="gallery">
			{#each gallery as a, i (a.id)}
				<button
					type="button"
					disabled={full || uploading}
					aria-label={'Добавить фото ' + (i + 1)}
					title={a.caption || a.name}
					onclick={() => select(a.id)}
				>
					<AttachmentImage id={a.id} variant="thumb" alt={a.caption || a.name} />
				</button>
			{/each}
		</div>
	{/if}
	<strong>К печати · {photos.length} из 12</strong>
	{#each photos as p, i (i)}
		{@const image = original(p.attachment_id)}
		<div class="row">
			<div class="shot">
				{#if image}
					{@const ratio = ((image.width || 1) * p.width) / ((image.height || 1) * p.height)}
					<div class="sample" style:--aspect={ratio}>
						<div
							style:width={100 / p.width + '%'}
							style:left={(-100 * p.x) / p.width + '%'}
							style:top={(-100 * p.y) / p.height + '%'}
						>
							<AttachmentImage id={image.id} variant="thumb" alt={p.description} />
						</div>
					</div>
				{:else if !media.loading && !media.error}
					<p>{ru.media.missing}</p>
				{/if}
			</div>
			<span>{i + 1}. {p.description}</span>
			{#if !readonly}
				<IconButton
					icon={Crop}
					label={'Изменить фрагмент ' + (i + 1)}
					disabled={uploading || !image}
					onclick={() => (edit = { index: i, photo: p })}
				/>
				<IconButton
					icon={X}
					label={'Убрать фрагмент ' + (i + 1)}
					onclick={() => onchange(photos.filter((_, idx) => idx !== i))}
				/>
			{/if}
		</div>
	{:else}<p>Без фото сводка займёт один лист A4.</p>{/each}
</div>
{#if edit}<CropPhoto initial={edit.photo} oncancel={() => (edit = null)} onapply={apply} />{/if}

<style>
	.block {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.buttons,
	.row,
	.gallery {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.buttons {
		justify-content: center;
		flex-wrap: wrap;
	}
	p {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.buttons + p {
		text-align: center;
		margin: var(--space-2) auto 0;
		max-width: var(--panel-width);
	}
	.gallery {
		overflow: auto;
		padding: var(--space-1);
	}
	.gallery button,
	.shot {
		flex: none;
		padding: 0;
		width: calc(2 * var(--space-12));
		height: calc(2 * var(--space-8));
		border-radius: var(--radius-sm);
		overflow: hidden;
		background: var(--bg);
		border: 1px solid var(--border);
	}
	.gallery button {
		cursor: pointer;
	}
	.gallery button:hover {
		border-color: var(--accent);
	}
	.gallery button:disabled {
		opacity: 0.6;
		cursor: default;
	}
	.gallery :global(img) {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.shot {
		display: grid;
		place-items: center;
	}
	.sample {
		position: relative;
		overflow: hidden;
		aspect-ratio: var(--aspect);
		width: min(100%, 2 * var(--space-8) * var(--aspect));
	}
	.sample div {
		position: absolute;
	}
	.sample :global(img) {
		display: block;
		width: 100%;
		height: auto;
	}
	.row {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	.row span {
		flex: 1;
		overflow-wrap: anywhere;
	}
</style>
