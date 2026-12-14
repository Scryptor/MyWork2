<script lang="ts">
	import { onMount } from 'svelte';
	import Copy from '@lucide/svelte/icons/copy';
	import Monitor from '@lucide/svelte/icons/monitor';
	import { onSessionReset } from '#lib/app/session-reset.js';
	import { ru } from '#lib/i18n/ru.js';
	import { formatPairingCode } from '#lib/mobile/pairing-code.js';
	import {
		startDesktopPairing,
		cancelDesktopPairing,
		desktopPairingActive,
		type DesktopPairing,
		type NetworkStatus
	} from '#lib/platform/network.js';
	import { beginSupport } from '#lib/support/journal.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Select from '#lib/ui/Select.svelte';

	let { host, manage }: { host: Extract<NetworkStatus, { mode: 'host' }>; manage: boolean } =
		$props();
	const t = ru.network;
	const addresses = $derived([...new Set(host.addresses)]);
	let address = $derived<string | null>(addresses.length === 1 ? addresses[0]! : null);
	let share = $state<'ok' | 'manual'>();
	let ticket = $state.raw<DesktopPairing>();
	let problem = $state('');
	let seconds = $state(0);
	let busy = $state(false);
	let deadline = 0;
	let alive = true;
	let checking = false;

	async function copy() {
		if (!address) return;
		const selected = address;
		const record = beginSupport();
		try {
			await navigator.clipboard.writeText('https://' + selected);
			if (selected === address) share = 'ok';
			record('copyAddress');
		} catch {
			if (selected === address) share = 'manual';
		}
	}
	async function start() {
		if (busy || ticket || !alive) return;
		busy = true;
		problem = '';
		const record = beginSupport();
		const issued = Date.now();
		try {
			const next = await startDesktopPairing();
			if (!alive) {
				await cancelDesktopPairing(next.id);
				return;
			}
			record('pairStarted');
			deadline = issued + next.ttl_seconds * 1000;
			seconds = next.ttl_seconds;
			ticket = next;
		} catch (error) {
			record('pairFailed');
			problem = error instanceof Error ? error.message : ru.platform.failed;
		} finally {
			busy = false;
		}
	}
	async function cancel() {
		const current = ticket;
		if (!current) return;
		ticket = undefined;
		busy = true;
		problem = '';
		try {
			await cancelDesktopPairing(current.id);
		} catch {
			problem = t.pinCancelFailed;
		} finally {
			busy = false;
		}
	}
	async function update() {
		const current = ticket;
		if (!current) return;
		seconds = Math.max(0, Math.ceil((deadline - Date.now()) / 1000));
		if (seconds === 0) {
			ticket = undefined;
			problem = t.pinEnded;
			return;
		}
		if (checking || document.hidden) return;
		checking = true;
		try {
			const active = await desktopPairingActive(current.id);
			if (ticket !== current) return;
			if (!active) ticket = undefined;
			problem = active ? '' : t.pinEnded;
		} catch {
			if (ticket === current) problem = t.pinLost;
		} finally {
			checking = false;
		}
	}
	onMount(() => {
		const timer = setInterval(update, 1000);
		function close() {
			alive = false;
			clearInterval(timer);
			void cancel();
		}
		const unsubscribe = onSessionReset(close);
		document.addEventListener('visibilitychange', update);
		window.addEventListener('pagehide', close);
		return () => {
			document.removeEventListener('visibilitychange', update);
			window.removeEventListener('pagehide', close);
			unsubscribe();
			close();
		};
	});
</script>

{#if addresses.length}
	<p>{t.activeHint}</p>
	{#if addresses.length > 1}<p>{t.selectNetwork}</p>{/if}
	<div class="links">
		{#if addresses.length > 1}
			<Select
				label={t.chooseLink}
				items={addresses.map((value) => ({ value, label: value }))}
				bind:value={
					() => address,
					(next) => {
						address = next;
						share = undefined;
					}
				}
			/>
		{:else}
			<strong class="address">{address}</strong>
		{/if}
		<Button icon={Copy} disabled={!address} onclick={copy}>{t.copyLink}</Button>
	</div>
	{#if share === 'ok'}
		<p role="status">{t.linkCopied}</p>
	{:else if share === 'manual'}
		<Callout tone="info">{t.copyManually} <code>https://{address}</code></Callout>
	{/if}
	{#if !host.discoverable}<Callout tone="warning">{t.noDiscovery}</Callout>{/if}
	{#if manage}
		{#if ticket}
			<div class="digits">
				<strong>{formatPairingCode(ticket.pin)}</strong>
				<span>{ru.mobile.left(seconds)}</span>
			</div>
			<p>{t.pinNext}</p>
			<div><Button onclick={cancel}>{t.cancelCode}</Button></div>
		{:else}
			<p>{t.readyForPin}</p>
			<div><Button variant="primary" {busy} onclick={start}>{t.showCode}</Button></div>
		{/if}
		{#if problem}<Callout tone="warning">{problem}</Callout>{/if}
		<Disclosure title={t.legacyHost} icon={Monitor} inset>
			<p>{t.legacyHint}</p>
			<strong class="address">{host.code}</strong>
		</Disclosure>
	{:else}
		<Callout tone="info">{t.askShare}</Callout>
	{/if}
{:else}
	<Callout tone="warning">{t.noAddress}</Callout>
{/if}

<style>
	p {
		margin: 0;
		color: var(--text-2);
	}
	.links,
	.digits {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.address,
	code,
	.digits strong {
		font-family: var(--font-mono);
		overflow-wrap: anywhere;
		user-select: text;
	}
	.address {
		font-size: var(--text-lg);
	}
	.digits {
		padding: var(--space-3);
		background: var(--accent-soft);
		border-radius: var(--radius-md);
		color: var(--accent-text);
	}
	.digits strong {
		font-size: var(--text-2xl);
		letter-spacing: var(--space-1);
	}
	.digits span {
		font-variant-numeric: tabular-nums;
	}
</style>
