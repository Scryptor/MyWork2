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
	let error = $state('');
	let retry = $state.raw<Blob | null>(null);
	let sent = $state(0);
	let remaining = $state(0);
	let ended = $state('');

	function finish(message: string) {
		clearInterval(timer);
		ended = message;
		cameraOpen = false;
		connecting = false;
		retry = null;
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

	async function send(photo: Blob) {
		checkTime();
		if (!token || sending) return;
		cameraOpen = false;
		sending = true;
		error = '';
		retry = null;
		const complete = beginSupport();
		try {
			await uploadMobilePhoto(token, photo);
			complete('photoSent');
			sent += 1;
			if (sent >= limit) finish(t.complete);
		} catch (e) {
			if (!token) return;
			if (e instanceof ApiError && [401, 403, 404, 410].includes(e.status)) {
				finish(t.closed);
			} else if (e instanceof ApiError && (e.code === 'network' || e.status >= 500)) {
				error = t.offline;
				retry = photo;
			} else {
				error = errorReason(e);
			}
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
			{#if ended}
				<Callout tone={sent === limit ? 'success' : 'info'}>{ended}</Callout>
				{#if sent !== limit}<SupportJournal section="phone" />{/if}
			{:else}
				{#if plainNetwork()}<Callout tone="warning">{t.plain}</Callout>{/if}
				{#if sending}
					<p role="status">{t.sending}</p>
				{:else if error}
					<Callout tone="danger">{error}</Callout>
					<SupportJournal section="phone" />
				{:else}
					<p>{t.connected}</p>
				{/if}
				<div class="actions">
					{#if retry}
						<Button variant="primary" size="lg" onclick={() => retry && send(retry)}>
							{t.retry}
						</Button>
					{/if}
					<Button
						variant={retry ? 'secondary' : 'primary'}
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
						accept="image/*"
						disabled={sending}
						onchange={(e) => {
							const file = e.currentTarget.files?.[0];
							e.currentTarget.value = '';
							if (file) void send(file);
						}}
					/>
				</div>
				<p class="remaining num">{ru.mobile.left(remaining)}</p>
				<CameraDialog
					bind:this={camera}
					bind:open={cameraOpen}
					max={sending ? 0 : 1}
					oncapture={send}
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
