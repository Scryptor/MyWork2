<script lang="ts">
	import Camera from '@lucide/svelte/icons/camera';
	import Images from '@lucide/svelte/icons/images';
	import { onMount } from 'svelte';
	import { uploadMobilePhoto } from '#lib/api/attachments.js';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { openCamera } from '#lib/api/mobile.js';
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import { beginSupport } from '#lib/support/journal.js';
	import { ru } from '#lib/i18n/ru.js';
	import { plainNetwork } from '#lib/mobile/transport.js';
	import { PHOTO_ACCEPT } from '#lib/ui/accept.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import CameraDialog from '#lib/ui/CameraDialog.svelte';
	import ProgressBar from '#lib/ui/ProgressBar.svelte';

	let { initialCode }: { initialCode: string | null } = $props();
	const t = ru.mobilePhotos;
	const limit = 10;
	let token: string | null = null;
	let deadline = 0;
	let timer: ReturnType<typeof setInterval> | undefined;
	let input = $state<HTMLInputElement | null>(null);
	let camera = $state<CameraDialog | null>(null);
	let cameraOpen = $state(false);
	let connecting = $state(true);
	let sending = $state(false);
	let queue = $state.raw<File[]>([]);
	let next = $state(0);
	let overLimit = $state(0);
	let unsent = $state(0);
	let pauseReason = $state('');
	let errors = $state<string[]>([]);
	const paused = $derived(sending ? undefined : queue[next]);
	let sent = $state(0);
	let remaining = $state(0);
	let ended = $state('');

	function finish(message: string) {
		clearInterval(timer);
		ended = message;
		cameraOpen = false;
		connecting = false;
		// Включаем текущий запрос, пока сервер не подтвердил его результат.
		const pending = queue.length - next;
		if (pending > 0) unsent = pending;
		queue = [];
		token = null;
	}

	function checkTime() {
		if (!token) return;
		remaining = Math.ceil((deadline - Date.now()) / 1000);
		if (remaining <= 0) finish(t.closed);
	}

	onMount(() => {
		if (!initialCode) {
			finish(t.closed);
			return;
		}
		const complete = beginSupport();
		void openCamera(initialCode).then(
			(camera) => {
				if (ended) return;
				complete('cameraReady');
				token = camera.token;
				deadline = Date.now() + camera.ttl_seconds * 1000;
				connecting = false;
				timer = setInterval(checkTime, 1000);
				checkTime();
			},
			(e: unknown) => {
				if (e instanceof ApiError && e.status === 429)
					finish(
						ru.auth.tooManyAttempts(e.body?.retry_after_secs ?? 60) +
							'. ' +
							ru.mobile.retryAfterLimit
					);
				else finish(e instanceof ApiError && e.code === 'network' ? t.unavailable : t.closed);
			}
		);
		return () => finish(t.closed);
	});

	function send(files: File[]) {
		checkTime();
		if (!token || sending || paused || !files.length) return;
		cameraOpen = false;
		errors = [];
		queue = files;
		next = 0;
		overLimit = 0;
		unsent = 0;
		void sendQueue();
	}

	async function sendQueue(skip = false) {
		if (sending || !token) return;
		pauseReason = '';
		if (skip) next += 1;
		sending = true;
		try {
			// Повреждённый файл не занимает место. Считаем только принятые фото.
			while (sent < limit) {
				const photo = queue[next];
				if (!photo) break;
				checkTime();
				if (!token) return;
				const complete = beginSupport();
				try {
					await uploadMobilePhoto(token, photo);
					if (!token) return;
					complete('photoSent');
					sent += 1;
				} catch (e) {
					if (!token) return;
					if (e instanceof ApiError && e.code === 'unavailable') {
						pauseReason = errorReason(e);
						return;
					}
					// При обрыве во время чтения ответа браузер может вернуть свою ошибку.
					// Снимок мог сохраниться, поэтому ждём решения пользователя.
					if (!(e instanceof ApiError) || e.code === 'network' || e.status >= 500) return;
					if ([401, 403, 404, 410].includes(e.status)) return finish(t.closed);
					if (e.body?.fields?.some((field) => field.code === 'too_many')) {
						errors.push(errorReason(e));
						break;
					}
					errors.push(t.failed(photo.name, errorReason(e)));
				}
				next += 1;
			}
			overLimit = queue.length - next;
			queue = [];
			if (sent >= limit) finish(overLimit ? t.limitReached : t.complete);
		} finally {
			sending = false;
		}
	}
</script>

<svelte:head>
	<title>{t.title} · MyWork</title>
</svelte:head>
<svelte:document onvisibilitychange={checkTime} />
<svelte:window onpagehide={() => finish(t.closed)} />

<main class="mw-page-center">
	<section class="mw-page-card" aria-labelledby="heading">
		<h1 id="heading">{t.title}</h1>
		{#if connecting}
			<p role="status">{t.connecting}</p>
		{:else}
			{#if sent || !ended}
				<div class="progress">
					<p class="num" role="status">{t.sent(sent, limit)}</p>
					<ProgressBar label={t.title} value={sent} max={limit} />
				</div>
			{/if}
			{#if unsent || (!sending && (errors.length || paused || overLimit))}
				<Callout tone="danger">
					{#each errors as reason, i (i)}
						<div>{reason}</div>
					{/each}
					{#if paused}<div>{pauseReason || t.offline(paused.name)}</div>{/if}
					{#if overLimit}<div>{t.omitted(overLimit)}</div>{/if}
					{#if unsent}<div>{t.unsent(unsent)}</div>{/if}
				</Callout>
			{/if}
			{#if ended}
				<Callout tone={sent === limit ? 'success' : 'info'}>{ended}</Callout>
				{#if sent !== limit}<SupportJournal section="phone" />{/if}
			{:else}
				{#if plainNetwork()}<Callout tone="warning">{t.plain}</Callout>{/if}
				{#if sending}
					<p role="status">{t.sending(next + 1, queue.length)}</p>
				{:else if errors.length || paused}
					<SupportJournal section="phone" />
				{:else}
					<p>{t.connected}</p>
				{/if}
				<div class="actions">
					{#if paused}
						<Button variant="primary" size="lg" onclick={() => sendQueue()}>
							{t.retry}
						</Button>
						<Button size="lg" onclick={() => sendQueue(true)}>{t.skip}</Button>
					{:else}
						<Button
							variant="primary"
							size="lg"
							icon={Camera}
							disabled={sending}
							onclick={() => camera?.show()}>{sent ? t.again : t.take}</Button
						>
						<Button size="lg" icon={Images} disabled={sending} onclick={() => input?.click()}>
							{t.choose}
						</Button>
						<input
							bind:this={input}
							type="file"
							hidden
							aria-label={t.file}
							accept={PHOTO_ACCEPT}
							multiple
							disabled={sending}
							onchange={(e) => {
								const files = Array.from(e.currentTarget.files ?? []);
								e.currentTarget.value = '';
								send(files);
							}}
						/>
					{/if}
				</div>
				<p class="remaining num">{ru.mobile.left(remaining)}</p>
				<CameraDialog
					bind:this={camera}
					bind:open={cameraOpen}
					max={sending || paused ? 0 : 1}
					oncapture={(file) => send([file])}
				>
					{#snippet errorAction()}
						<SupportJournal section="phone" />
					{/snippet}
				</CameraDialog>
			{/if}
		{/if}
	</section>
</main>

<style>
	.mw-page-card {
		min-width: 0;
		overflow-wrap: anywhere;
		font-size: var(--text-lg);
	}
	.actions,
	.progress {
		display: grid;
		gap: var(--space-3);
	}
	.remaining {
		text-align: center;
		font-size: var(--text-md);
	}
</style>
