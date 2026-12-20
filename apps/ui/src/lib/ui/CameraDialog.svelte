<!-- Live camera in a dialog: «Снять» (or Space) shoots a JPEG into `oncapture`, several in a row. -->
<script lang="ts">
	import { beginFailure } from '#lib/support/journal.js';
	import Camera from '@lucide/svelte/icons/camera';
	import { untrack, type Snippet } from 'svelte';
	import { nowLocal } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from './Button.svelte';
	import { cameraErrorText, cameraFileName, canStreamVideo, useSystemCamera } from './camera.js';
	import Dialog from './Dialog.svelte';
	import Select from './Select.svelte';

	let {
		open = $bindable(false),
		max,
		oncapture,
		errorAction
	}: {
		open: boolean;
		/** How many more pictures may be taken; the parent lowers it as they are added. */
		max: number;
		oncapture: (file: File) => void;
		errorAction?: Snippet;
	} = $props();

	const systemCamera = useSystemCamera();
	let input = $state<HTMLInputElement | null>(null);
	let video = $state<HTMLVideoElement | null>(null);
	let stream = $state.raw<MediaStream | null>(null);
	let devices = $state.raw<MediaDeviceInfo[]>([]);
	let deviceId = $state('');
	let error = $state('');
	let ready = $state(false);
	let shots = $state(0);
	const selected = $derived(
		error
			? deviceId
			: deviceId || stream?.getVideoTracks()[0]?.getSettings().deviceId || devices[0]?.deviceId
	);

	/** Системную съёмку на телефоне запускаем непосредственно по нажатию. */
	export function show() {
		if (systemCamera) input?.click();
		else open = true;
	}

	function stop() {
		stream?.getTracks().forEach((t) => t.stop());
		stream = null;
		ready = false;
	}

	// Starts the camera when the dialog opens (or another camera is chosen), stops it when it closes.
	$effect(() => {
		if (!open) return;
		const record = beginFailure('Камера', 'phone');
		if (!canStreamVideo()) {
			record('Камера недоступна');
			error = cameraErrorText();
			return;
		}
		const wanted = deviceId;
		let cancelled = false;
		untrack(() => (error = ''));
		(async () => {
			try {
				const next = await navigator.mediaDevices.getUserMedia({
					video: {
						...(wanted
							? { deviceId: { exact: wanted } }
							: { facingMode: { ideal: 'environment' } }),
						width: { ideal: 1920 },
						height: { ideal: 1080 }
					},
					audio: false
				});
				if (cancelled) {
					next.getTracks().forEach((t) => t.stop());
					return;
				}
				stream = next;
			} catch (e) {
				if (cancelled) return;
				record(e);
				error = cameraErrorText(e);
				if (typeof e === 'object' && e !== null && 'name' in e && e.name === 'NotAllowedError')
					return;
			}
			// Если первая камера занята, можно перейти на другую прямо в этом окне.
			try {
				const all = await navigator.mediaDevices.enumerateDevices();
				if (!cancelled) devices = all.filter((d) => d.kind === 'videoinput' && d.deviceId);
			} catch {
				// Список не обязателен для съёмки. При сбое оставляем прежний выбор и причину отказа.
			}
		})();
		return () => {
			cancelled = true;
			untrack(stop);
		};
	});

	$effect(() => {
		if (video) video.srcObject = stream;
	});

	// A closed dialog forgets its camera and count: the chosen one may be gone by the next open.
	$effect(() => {
		if (open) return;
		untrack(() => {
			deviceId = '';
			devices = [];
			shots = 0;
		});
	});

	const canShoot = $derived(ready && !error && max > 0);

	function shoot() {
		if (!canShoot || !video || video.videoWidth === 0) return;
		const canvas = document.createElement('canvas');
		canvas.width = video.videoWidth;
		canvas.height = video.videoHeight;
		canvas.getContext('2d')?.drawImage(video, 0, 0);
		canvas.toBlob(
			(blob) => {
				if (!blob) return;
				shots += 1;
				oncapture(new File([blob], cameraFileName(nowLocal()), { type: 'image/jpeg' }));
			},
			'image/jpeg',
			0.9
		);
	}

	function onkeydown(e: KeyboardEvent) {
		if (!open || e.code !== 'Space' || e.repeat || e.defaultPrevented) return;
		// Buttons, the camera chooser and fields take Space for themselves.
		if (
			e.target instanceof Element &&
			e.target.closest('button, select, input, textarea, [role="combobox"], [role="option"]')
		) {
			return;
		}
		e.preventDefault();
		shoot();
	}
</script>

<svelte:window {onkeydown} />

{#if systemCamera}
	<input
		bind:this={input}
		type="file"
		hidden
		aria-label={ru.camera.snapshot}
		accept="image/*"
		capture="environment"
		disabled={max <= 0}
		onchange={(event) => {
			const file = event.currentTarget.files?.[0];
			event.currentTarget.value = '';
			if (file && max > 0) oncapture(file);
		}}
	/>
{/if}

<Dialog bind:open title={ru.camera.title} size="lg">
	<div class="camera">
		{#if error}
			<p class="error" role="alert">{error}</p>
		{:else}
			<video
				bind:this={video}
				class="live"
				autoplay
				muted
				playsinline
				onloadedmetadata={() => (ready = true)}
			></video>
		{/if}
		{#if devices.length > 1}
			<Select
				label={ru.camera.choose}
				bind:value={
					() => selected || null,
					(v) => {
						// Only a real choice restarts the stream.
						if (v && v !== selected) deviceId = v;
					}
				}
				items={devices.map((d, i) => ({
					value: d.deviceId,
					label: d.label || `${ru.camera.choose} ${i + 1}`
				}))}
			/>
		{/if}
		{#if shots > 0}<p class="shots num">{ru.camera.shot}: {shots}</p>{/if}
	</div>
	{#snippet footer()}
		{#if error}
			{@render errorAction?.()}
			<Button onclick={() => (open = false)}>{ru.common.close}</Button>
		{:else}
			<Button icon={Camera} variant="primary" disabled={!canShoot} onclick={shoot}>
				{ru.camera.shoot}
			</Button>
			<Button onclick={() => (open = false)}>{ru.camera.done}</Button>
		{/if}
	{/snippet}
</Dialog>

<style>
	.camera {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.live {
		display: block;
		width: 100%;
		max-height: 60vh;
		border-radius: var(--radius-md);
		background: var(--surface-2);
		object-fit: contain;
	}
	.error {
		margin: 0;
		padding: var(--space-4);
		border-radius: var(--radius-md);
		background: var(--danger-soft);
		color: var(--danger-text);
	}
	.shots {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
