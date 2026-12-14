<script lang="ts">
	import { onMount } from 'svelte';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import type { MobileTarget } from '$api/MobileTarget';
	import type { MobileTicketStatus } from '$api/MobileTicketStatus';
	import { ApiError } from '#lib/api/client.js';
	import { createTicket } from '#lib/api/mobile.js';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { status } from '#lib/platform/network.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { addresses, mobileLink, qrRows } from './address.js';

	let { target, onclose }: { target: MobileTarget; onclose?: () => void } = $props();
	const t = ru.mobile;
	const login = $derived(target.kind === 'login');
	let origins = $state.raw<string[]>([]);
	let origin = $state<string | null>(null);
	let ticket = $state.raw<Awaited<ReturnType<typeof createTicket>>>();
	let busy = $state(true);
	let problem = $state('');
	let hint = $state('');
	let seconds = $state(0);
	let deadline = 0;
	let result = $state.raw<MobileTicketStatus>({ kind: 'pending' });
	let checking: AbortController | undefined;
	let watching = false;
	let closed = $state(false);
	let destroyed = false;
	let closing: Promise<void> | undefined;
	let pending: Promise<void> | undefined;
	const rows = $derived(
		!closed && ticket && origin && seconds > 0 && result.kind === 'pending'
			? qrRows(mobileLink(origin, target, ticket.code))
			: []
	);
	const path = $derived(
		rows
			.map((row, y) =>
				Array.from(
					row.matchAll(/1+/g),
					(m) => 'M' + m.index + ' ' + y + 'h' + m[0].length + 'v1h-' + m[0].length + 'z'
				).join('')
			)
			.join('')
	);

	function updateTime() {
		seconds = Math.max(0, Math.ceil((deadline - Date.now()) / 1000));
	}

	function stopChecking() {
		watching = false;
		checking?.abort();
		checking = undefined;
	}

	async function tick() {
		updateTime();
		if (!watching || checking || !ticket || document.hidden) return;
		const request = new AbortController();
		checking = request;
		const started = Date.now();
		const timeout = setTimeout(() => request.abort(), 5000);
		try {
			const next = await ticket.status(request.signal);
			// Старый ответ может прийти уже после перевыпуска или закрытия окна.
			if (request.signal.aborted || next.kind === 'pending') return;
			watching = false;
			result = next;
			if (next.kind === 'camera') {
				deadline = started + next.ttl_seconds * 1000;
				updateTime();
			}
		} catch (error) {
			if (request.signal.aborted) return;
			// На сервере прежней версии остаётся обычный отсчёт. При обрыве
			// связи повторяем проверку, не отзывая пригодный для входа код.
			if (error instanceof ApiError && error.status === 404) watching = false;
			if (error instanceof ApiError && error.status === 401) {
				watching = false;
				result = { kind: 'closed' };
			}
		} finally {
			clearTimeout(timeout);
			if (checking === request) {
				checking = undefined;
				// Последняя проверка учитывает вход у самой границы срока QR.
				if (result.kind === 'camera' || started >= deadline + 3000) watching = false;
			}
		}
	}

	// После десятого фото сервер закрывает камеру досрочно. Проверяем по
	// сигналу о снимке и при возвращении в окно, без опроса все десять минут.
	function recheck() {
		if (!document.hidden && result.kind === 'camera') {
			stopChecking();
			watching = true;
		}
		void tick();
	}

	async function issue() {
		stopChecking();
		result = { kind: 'pending' };
		busy = true;
		problem = '';
		try {
			if (ticket) {
				await ticket.revoke();
				ticket = undefined;
			}
			// До перевыпуска кода хост мог отключить HTTP или сменить адрес.
			const network = isTauri() ? await status() : window.location.origin;
			origins = addresses(network, target.kind);
			if (!origin || !origins.includes(origin)) origin = origins[0] ?? null;
			if (!origin) {
				hint =
					typeof network === 'string' ? t.https : network.mode === 'local' ? t.local : t.noAddress;
				return;
			}
			if (closed) return;
			const start = Date.now();
			ticket = await createTicket(target);
			deadline = start + 1000 * ticket.ttl_seconds;
			updateTime();
			watching = !closed;
		} catch {
			problem = ticket ? t.revokeFailed : t.failed;
		} finally {
			busy = false;
		}
	}
	function refresh() {
		if (pending || closed) return;
		pending = issue().finally(() => {
			pending = undefined;
		});
	}
	function close() {
		if (closed) return;
		closed = true;
		stopChecking();
		result = { kind: 'pending' };
		closing = (async () => {
			if (pending) await pending;
			if (ticket) {
				await ticket.revoke();
				ticket = undefined;
			}
		})()
			.catch(() => {
				problem = t.revokeFailed;
			})
			.finally(() => onclose?.());
	}
	async function restore(event: PageTransitionEvent) {
		if (!event.persisted || !closed) return;
		await closing;
		if (!destroyed) closed = false;
	}
	onMount(() => {
		refresh();
		const interval = setInterval(tick, 1000);
		const unsubscribe = login ? undefined : watchListChanges('photo', recheck);
		window.addEventListener('pagehide', close);
		window.addEventListener('pageshow', restore);
		document.addEventListener('visibilitychange', recheck);
		return () => {
			destroyed = true;
			clearInterval(interval);
			unsubscribe?.();
			window.removeEventListener('pageshow', restore);
			window.removeEventListener('pagehide', close);
			document.removeEventListener('visibilitychange', recheck);
			close();
		};
	});
</script>

<div class="pairing">
	{#if hint}
		<Callout tone="info">{hint}</Callout>
	{:else if result.kind === 'signed_in'}
		<Callout tone="success" title={t.connected}>{t.signedIn}</Callout>
	{:else if result.kind === 'camera' || (!login && result.kind === 'closed')}
		{#if result.kind === 'camera' && seconds > 0}
			<Callout tone="success" title={t.connected}>{t.cameraReady}</Callout>
			<p class="notice">{t.replaceCamera}</p>
		{:else}
			<Callout tone="info">{t.cameraEnded}</Callout>
		{/if}
		{@render actions()}
	{:else}
		{#if origins.length > 1}
			<Select
				label={t.address}
				bind:value={origin}
				items={origins.map((value) => ({ value, label: value }))}
			/>
		{:else if origin}
			<strong class="address">{origin}</strong>
		{/if}
		{#if problem}
			<Callout tone="danger">{problem}</Callout>
		{:else if busy || closed}
			<p role="status">{ru.common.loading}</p>
		{:else if rows.length}
			{#if origin?.startsWith('http://')}
				<Callout tone="warning">{t.httpWarning}</Callout>
			{/if}
			<p>{login ? t.scan : t.photo}</p>
			<svg
				role="img"
				aria-label={login ? t.qrLogin : t.qrCapture}
				viewBox={'0 0 ' + rows.length + ' ' + rows.length}
				shape-rendering="crispEdges"
			>
				<path d={path} />
			</svg>
			{#if login && ticket?.pin}
				<strong class="pin">{ticket.pin}</strong>
				<p class="notice">{t.warning}</p>
			{/if}
		{:else if result.kind === 'closed' && seconds > 0}
			<Callout tone="warning">{t.codeClosed}</Callout>
		{:else}
			<Callout tone="info">{login ? t.expired : t.cameraExpired}</Callout>
		{/if}
		{@render actions()}
	{/if}
</div>

{#snippet actions()}
	<div class="actions">
		{#if !closed && ticket && seconds > 0 && !problem && result.kind !== 'closed'}
			<span>{t.left(seconds)}</span>
		{/if}
		<Button icon={RefreshCw} variant="ghost" busy={closed || busy} onclick={refresh}
			>{problem ? ru.common.retry : t.refresh}</Button
		>
	</div>
{/snippet}

<style>
	.pairing {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
		text-align: center;
	}
	.address {
		overflow-wrap: anywhere;
		color: var(--text-2);
		font-weight: 500;
	}
	p {
		margin: 0;
		text-wrap: pretty;
	}
	svg {
		display: block;
		width: min(100%, var(--qr-width));
		aspect-ratio: 1;
		justify-self: center;
		fill: var(--qr-ink);
		background: var(--qr-background);
		border-radius: var(--radius-md);
	}
	.pin {
		font-size: var(--text-2xl);
		font-family: var(--font-mono);
		letter-spacing: var(--space-1);
		color: var(--accent-text);
	}
	.notice {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		align-items: center;
		gap: var(--space-3);
		color: var(--text-2);
		font-variant-numeric: tabular-nums;
	}
</style>
