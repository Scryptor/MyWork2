<script lang="ts">
	import { onMount } from 'svelte';
	import Copy from '@lucide/svelte/icons/copy';
	import Monitor from '@lucide/svelte/icons/monitor';
	import Settings from '@lucide/svelte/icons/settings';
	import { onSessionReset } from '#lib/app/session-reset.js';
	import { desktopInvite as invitation } from '#lib/i18n/desktop-invite.js';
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
	import WizardStep from '#lib/ui/WizardStep.svelte';
	import NetworkAddress from './NetworkAddress.svelte';

	let {
		host,
		manage,
		onfinish,
		onrefresh,
		onstop,
		disabled = false
	}: {
		host: Extract<NetworkStatus, { mode: 'host' }>;
		manage: boolean;
		onfinish?: () => void;
		onrefresh?: () => void;
		onstop?: () => void;
		disabled?: boolean;
	} = $props();
	const t = ru.network;
	let step = $state<1 | 2 | 3>(1);
	const addresses = $derived([...new Set(host.addresses)]);
	let address = $derived<string | null>(addresses.length === 1 ? addresses[0]! : null);
	const link = $derived(address ? 'https://' + address : '');
	let share = $state<'ok' | 'manual'>();
	let ticket = $state.raw<DesktopPairing>();
	let problem = $state('');
	let notice = $state('');
	let seconds = $state(0);
	let busy = $state(false);
	const locked = $derived(disabled || busy);
	const heading = $derived.by(() => {
		if (step === 1) return { title: invitation.ip, hint: invitation.ipHint };
		if (step === 2) return { title: invitation.open, hint: invitation.path };
		return { title: invitation.enter, hint: ticket ? invitation.why : undefined };
	});
	let deadline = 0;
	let alive = true;
	let checking = false;

	$effect(() => {
		if ((step > 1 && !link) || (step === 3 && !manage)) {
			step = 1;
			share = undefined;
			void cancel();
		}
	});

	async function copy() {
		if (!link) return;
		const selected = link;
		const record = beginSupport();
		try {
			await navigator.clipboard.writeText(selected);
			if (step === 2 && selected === link) share = 'ok';
			record('copyAddress');
		} catch {
			if (step === 2 && selected === link) share = 'manual';
		}
	}
	async function start() {
		if (locked || ticket || !alive || !manage || !link) return;
		busy = true;
		problem = '';
		notice = '';
		share = undefined;
		const record = beginSupport();
		const issued = Date.now();
		try {
			const next = await startDesktopPairing();
			if (!alive || !manage || !link) {
				await cancelDesktopPairing(next.id);
				return;
			}
			record('pairStarted');
			deadline = issued + next.ttl_seconds * 1000;
			seconds = next.ttl_seconds;
			ticket = next;
			step = 3;
		} catch (error) {
			record('pairFailed', undefined, error);
			problem = error instanceof Error ? error.message : ru.platform.failed;
		} finally {
			busy = false;
		}
	}
	async function cancel() {
		const current = ticket;
		if (!current) return true;
		ticket = undefined;
		busy = true;
		problem = '';
		try {
			await cancelDesktopPairing(current.id);
			notice = invitation.cancelled;
			return true;
		} catch {
			problem = t.pinCancelFailed;
			return false;
		} finally {
			busy = false;
		}
	}
	async function back() {
		if (locked || !(await cancel()) || !alive) return;
		step = step === 3 ? 2 : 1;
		share = undefined;
		problem = '';
	}
	async function finish() {
		if (locked || !(await cancel()) || !alive) return;
		onfinish?.();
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
			problem = '';
			if (!active) {
				ticket = undefined;
				notice = invitation.inactive;
			}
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

<WizardStep
	{step}
	total={manage ? 3 : 2}
	{...heading}
	onback={step > 1 ? back : undefined}
	busy={locked}
>
	{#if step === 1}
		{#if addresses.length}
			<NetworkAddress
				options={addresses.map((value) => ({ value, label: value }))}
				bind:value={address}
				device="computer"
				disabled={locked}
			/>
		{:else}
			<Callout tone="warning">{t.noAddress}</Callout>
		{/if}
		{#if manage && onstop}
			<Disclosure title={invitation.manage} icon={Settings} inset>
				<p>{invitation.stopHint}</p>
				<div><Button disabled={locked} onclick={onstop}>{t.stop}</Button></div>
			</Disclosure>
		{/if}
	{:else if step === 2}
		{#if host.discoverable}
			<p>{invitation.search}</p>
		{:else}
			<Callout tone="warning">{t.noDiscovery}</Callout>
		{/if}
		<div class="links">
			<code>{link}</code>
			<Button icon={Copy} disabled={locked} onclick={copy}>{t.copyLink}</Button>
		</div>
		{#if share === 'ok'}
			<p role="status">{invitation.copied}</p>
		{:else if share === 'manual'}
			<Callout tone="info">{t.copyManually}</Callout>
		{/if}
		<p>{host.discoverable ? invitation.fallback : invitation.manual} {invitation.paste}</p>
		{#if manage}
			<Disclosure title={t.legacyHost} icon={Monitor} inset>
				<p>{invitation.legacy}</p>
				<code>{host.code}</code>
			</Disclosure>
			<p>{invitation.ready}</p>
		{/if}
	{:else if manage}
		{#if ticket}
			<div class="digits">
				<strong>{formatPairingCode(ticket.pin)}</strong>
				<span>{ru.mobile.left(seconds)}</span>
			</div>
			<p>{invitation.digits}</p>
			<p>{invitation.finish}</p>
		{:else if notice}
			<Callout tone="info">{notice}</Callout>
		{/if}
	{/if}
	{#if !manage}<Callout tone="info">{t.askShare}</Callout>{/if}
	{#if problem}<Callout tone="warning">{problem}</Callout>{/if}

	{#snippet actions()}
		{#if step === 1}
			<Button variant="primary" disabled={locked || !address} onclick={() => (step = 2)}>
				{ru.common.next}
			</Button>
			{#if onrefresh}
				<Button variant="ghost" disabled={locked} onclick={onrefresh}>{invitation.refresh}</Button>
			{/if}
		{:else if step === 2 && manage}
			<Button variant="primary" {busy} disabled={locked} onclick={start}>{t.showCode}</Button>
		{:else}
			{#if manage && ticket}
				<Button disabled={locked} onclick={cancel}>{t.cancelCode}</Button>
			{:else if manage}
				<Button disabled={locked} onclick={start}>{invitation.again}</Button>
			{/if}
			{#if onfinish}
				<Button variant="primary" disabled={locked} onclick={finish}>{invitation.done}</Button>
			{/if}
		{/if}
	{/snippet}
</WizardStep>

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
	code,
	.digits strong {
		font-family: var(--font-mono);
		overflow-wrap: anywhere;
		user-select: text;
	}
	code {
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
