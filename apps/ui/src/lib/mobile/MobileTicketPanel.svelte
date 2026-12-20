<script lang="ts">
	import { onMount } from 'svelte';
	import Network from '@lucide/svelte/icons/network';
	import QrCode from '@lucide/svelte/icons/qr-code';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import type { MobileTarget } from '$api/MobileTarget';
	import type { MobileTicketStatus } from '$api/MobileTicketStatus';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { createTicket } from '#lib/api/mobile.js';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { status } from '#lib/platform/network.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import { ru } from '#lib/i18n/ru.js';
	import { ticketAddress } from '#lib/i18n/ticket-address.js';
	import NetworkAddress from '#lib/settings/NetworkAddress.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { beginSupport, recordSupport } from '#lib/support/journal.js';
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import { addresses, configuredOrigin, mobileLink } from './address.js';
	import { formatPairingCode } from './pairing-code.js';
	import TicketHelp from './TicketHelp.svelte';
	import TicketQr from './TicketQr.svelte';

	let { target, onclose }: { target: MobileTarget; onclose?: () => void } = $props();
	const t = ru.mobile;
	const login = $derived(target.kind === 'login');
	let origins = $state.raw<string[]>([]);
	let origin = $state<string | null>(null);
	let chosen: string | null = null;
	const choosing = $derived(!origin && origins.length > 0);
	let addressLost = $state(false);
	const choiceHint = $derived(addressLost ? ticketAddress.lost : ru.network.selectNetwork);
	const secureOnly = $derived(origins.every((value) => value.startsWith('https://')));
	const options = $derived(
		origins.map((value) => ({ value, label: secureOnly ? new URL(value).host : value }))
	);
	let selectedOrigin = $state<string | null>(null);
	let editingAddress = $state(false);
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
	let slow = $state(false);
	let pollProblem = $state('');
	let showJournal = $state(false);
	let openedCamera = $state(false);
	let retryAt = 0;
	let hintAt = 0;
	const active = $derived(
		!!ticket && !closed && !busy && !problem && seconds > 0 && result.kind === 'pending'
	);
	const camera = $derived(result.kind === 'camera' && seconds > 0);
	const helpStatus = $derived.by(() => {
		if (hint || problem) return hint || problem;
		if (busy || closed) return ru.common.loading;
		if (choosing) return choiceHint;
		if (result.kind === 'signed_in') return t.confirmed;
		if (camera) return pollProblem || t.cameraReady;
		if (openedCamera) return t.cameraEnded;
		if (seconds <= 0) return login ? t.expired : t.cameraExpired;
		if (result.kind === 'closed') return t.codeClosed;
		return pollProblem || (login ? t.waiting : t.waitingCamera);
	});

	function updateTime() {
		const now = Date.now();
		const remaining = Math.max(0, Math.ceil((deadline - now) / 1000));
		if (active && remaining === 0) recordSupport('qrExpired');
		seconds = remaining;
		slow = now >= hintAt;
	}

	function stopChecking() {
		watching = false;
		checking?.abort();
		checking = undefined;
	}

	async function tick() {
		updateTime();
		if (!watching || checking || !ticket || document.hidden || Date.now() < retryAt) return;
		const request = new AbortController();
		checking = request;
		const started = Date.now();
		const finish = beginSupport();

		function failed(message: string, status?: number, reason?: unknown) {
			if (!pollProblem) finish('qrPollingError', status, reason);
			pollProblem = message;
			// Если связь восстановится, уже открытый предпросмотр останется доступен.
			showJournal = true;
		}
		function release() {
			if (checking !== request) return;
			checking = undefined;
			// Последняя проверка учитывает вход у самой границы срока QR.
			if (result.kind === 'camera' || started >= deadline + 3000) watching = false;
		}
		const timeout = setTimeout(() => {
			if (checking !== request) return;
			request.abort();
			failed(t.pollFailed);
			release();
		}, 5000);
		try {
			const next = await ticket.status(request.signal);
			// Старый ответ может прийти уже после перевыпуска или закрытия окна.
			if (request.signal.aborted) return;
			pollProblem = '';
			if (next.kind === 'pending') return;
			watching = false;
			if (next.kind !== result.kind) {
				if (next.kind === 'signed_in') finish('signedIn');
				else if (next.kind === 'camera') finish('cameraReady');
				else if (seconds > 0) finish('qrClosed');
			}
			result = next;
			if (next.kind === 'camera') {
				openedCamera = true;
				deadline = started + next.ttl_seconds * 1000;
				updateTime();
			}
		} catch (error) {
			if (request.signal.aborted) return;
			// На старом сервере остаётся обычный отсчёт. При обрыве связи
			// повторяем проверку, не отзывая пригодный для входа код.
			const status = error instanceof ApiError ? error.status : undefined;
			if (status === 401) {
				watching = false;
				pollProblem = '';
				result = { kind: 'closed' };
				finish('qrClosed', status);
			} else if (status === 404) {
				watching = false;
				failed(t.pollUnavailable, status, error);
			} else if (error instanceof ApiError && status === 429) {
				retryAt = Date.now() + 1000 * (error.body?.retry_after_secs ?? 60);
				failed(t.pollLimit, status, error);
			} else {
				failed(t.pollFailed, status, error);
			}
		} finally {
			clearTimeout(timeout);
			release();
		}
	}

	// После десятого фото сервер закрывает камеру досрочно. Проверяем по
	// сигналу о снимке и при возвращении в окно, без опроса все десять минут.
	function recheck() {
		if (busy || closed) return;
		if (!document.hidden && result.kind === 'camera') {
			stopChecking();
			watching = true;
		}
		void tick();
	}

	async function issue() {
		stopChecking();
		const finish = beginSupport();
		busy = true;
		editingAddress = false;
		selectedOrigin = null;
		problem = '';
		pollProblem = '';
		showJournal = false;
		retryAt = 0;
		hint = '';
		try {
			if (ticket) {
				await ticket.revoke();
				ticket = undefined;
				result = { kind: 'pending' };
				openedCamera = false;
			}
			// До перевыпуска кода хост мог отключить HTTP или сменить адрес.
			const network = isTauri() ? await status() : window.location.origin;
			origins = addresses(network, target.kind);
			addressLost = !!chosen && !origins.includes(chosen);
			if (addressLost) {
				// Даже единственный оставшийся адрес должен подтвердить сам пользователь.
				chosen = null;
				origin = null;
				if (origins.length === 1) selectedOrigin = origins[0]!;
			} else {
				const preferred = configuredOrigin(network, target.kind);
				origin = chosen ?? (origins.length === 1 || origins[0] === preferred ? origins[0]! : null);
			}
			if (!origins.length) {
				hint =
					typeof network === 'string' ? t.https : network.mode === 'local' ? t.local : t.noAddress;
				finish('qrFailed');
				return;
			}
			if (!origin || closed) return;
			const start = Date.now();
			ticket = await createTicket(target);
			deadline = start + 1000 * ticket.ttl_seconds;
			hintAt = start + 15_000;
			updateTime();
			watching = !closed;
			if (!closed) finish(seconds ? 'qrIssued' : 'qrExpired');
		} catch (error) {
			problem = ticket
				? t.revokeFailed
				: error instanceof ApiError && error.code !== 'network'
					? errorReason(error)
					: t.failed;
			finish('qrFailed', error instanceof ApiError ? error.status : undefined, error);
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
	function chooseOrigin(next: string | null) {
		if (!next || busy || closed) return;
		chosen = next;
		origin = next;
		if (!ticket) refresh();
	}
	function close() {
		if (closed) return;
		closed = true;
		stopChecking();
		result = { kind: 'pending' };
		openedCamera = false;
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
	{:else if openedCamera}
		{#if camera}
			<Callout tone="success" title={t.connected}>{t.cameraReady}</Callout>
			<p class="notice">{t.replaceCamera}</p>
		{:else}
			<Callout tone="info">{t.cameraEnded}</Callout>
		{/if}
		{#if problem}<Callout tone="danger">{problem}</Callout>{/if}
		{@render actions()}
	{:else}
		{#if origin && origins.length === 1}
			<strong class="address">{origin}</strong>
		{/if}
		{#if problem}
			<Callout tone="danger">{problem}</Callout>
		{:else if busy || closed}
			<p role="status">{ru.common.loading}</p>
		{:else if choosing}
			<div class="network">
				<h3>{t.address}</h3>
				<p role="status">{choiceHint}</p>
				<NetworkAddress {options} device="phone" bind:value={selectedOrigin} />
				<Button
					icon={QrCode}
					variant="primary"
					disabled={!selectedOrigin}
					onclick={() => chooseOrigin(selectedOrigin)}>{ticketAddress.show}</Button
				>
			</div>
		{:else if active && ticket && origin}
			{#if origin?.startsWith('http://')}
				<Callout tone="warning">{t.httpWarning}</Callout>
			{/if}
			<p>{login ? t.scan : t.photo}</p>
			<TicketQr
				link={mobileLink(origin, target, ticket.code)}
				label={login ? t.qrLogin : t.qrCapture}
			/>
			{#if login && ticket?.pin}
				<strong class="pin">{formatPairingCode(ticket.pin)}</strong>
				<p class="notice">{t.warning}</p>
			{/if}
		{:else if result.kind === 'closed' && seconds > 0}
			<Callout tone="warning">{t.codeClosed}</Callout>
		{:else}
			<Callout tone="info">{login ? t.expired : t.cameraExpired}</Callout>
		{/if}
		{#if !choosing || problem}{@render actions()}{/if}
		{#if origin && origins.length > 1 && !busy && !closed}
			<div class="network">
				<Disclosure
					title={ticketAddress.change}
					icon={Network}
					meta={origin}
					bind:expanded={editingAddress}
					inset
				>
					{#if editingAddress}
						<Select
							label={t.address}
							hint={active ? ticketAddress.hint : undefined}
							bind:value={() => origin, chooseOrigin}
							items={origins.map((value) => ({ value, label: value }))}
						/>
					{/if}
				</Disclosure>
			</div>
		{/if}
	{/if}
	{#if pollProblem}
		<p class="notice" role="status">{pollProblem}</p>
	{:else if active && slow}
		<p class="notice" role="status">{t.slow}</p>
	{/if}
	<div class="support">
		<TicketHelp
			{login}
			{origin}
			{active}
			status={helpStatus}
			seconds={active || camera ? seconds : 0}
			warning={!!(pollProblem || problem)}
		/>
		{#if showJournal || problem || hint}<SupportJournal section="phone" />{/if}
	</div>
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
	.network {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		text-align: left;
	}
	h3 {
		margin: 0;
		font-size: var(--text-md);
	}
	p {
		margin: 0;
		text-wrap: pretty;
	}
	.support {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: var(--space-2);
		padding-top: var(--space-2);
		border-top: 1px solid var(--border);
	}
	.support :global(.btn.ghost) {
		color: var(--accent-text);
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
