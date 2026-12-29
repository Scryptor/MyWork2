<script lang="ts">
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import type { LabelImage } from '$api/LabelImage';
	import { photoAccept, type Images } from './images.js';
	import { failure } from './printers.svelte.js';
	let {
		images,
		onpick,
		label = 'Выберите изображение',
		onbusy
	}: {
		images: Images;
		label?: string;
		onpick: (image: LabelImage) => void;
		onbusy?: (busy: boolean) => void;
	} = $props();
	let busy = $state(false),
		error = $state('');
	async function load(files: File[]) {
		if (!files[0] || busy) return;
		busy = true;
		error = '';
		onbusy?.(true);
		try {
			onpick(await images.upload(files[0]));
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
			onbusy?.(false);
		}
	}
</script>

<FileDrop
	accept={photoAccept}
	multiple={false}
	{label}
	disabled={busy}
	onfiles={(files) => void load(files)}
>
	<div class="tip">{busy ? 'Загрузка…' : label + ' · PNG или JPEG до 10 МБ'}</div>
</FileDrop>
{#if error}<span role="alert">{error}</span>{/if}

<style>
	.tip {
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	span {
		color: var(--danger-text);
	}
</style>
