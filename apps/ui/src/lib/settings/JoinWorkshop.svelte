<script lang="ts">
	import Link from '@lucide/svelte/icons/link';
	import Search from '@lucide/svelte/icons/search';
	import Server from '@lucide/svelte/icons/server';
	import { onMount, untrack } from 'svelte';
	import { getToken } from '#lib/api/session.js';
	import { onSessionReset, sessionEpoch, settleQueues } from '#lib/app/session-reset.js';
	import { joinWorkshop as copy } from '#lib/i18n/join-workshop.js';
	import { ru } from '#lib/i18n/ru.js';
	import PairingCode from '#lib/mobile/PairingCode.svelte';
	import {
		findWorkshops,
		forgetWorkshop,
		inspectWorkshop,
		useWorkshop,
		type Candidate,
		type Workshop
	} from '#lib/platform/network.js';
	import { beginSupport } from '#lib/support/journal.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import OptionCard from '#lib/ui/OptionCard.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import WizardStep from '#lib/ui/WizardStep.svelte';

	let {
		busy = $bindable(),
		error = $bindable(),
		direct = false,
		onback
	}: {
		busy: string;
		error: string;
		direct?: boolean;
		onback?: () => void;
	} = $props();

	const t = ru.network;
	let afterTransfer = $state(untrack(() => direct));
	let method = $state<'search' | 'address' | undefined>(
		untrack(() => direct) ? 'address' : undefined
	);
	let addressInput = $state<HTMLInputElement | null>(null);
	let address = $state('');
	let results = $state.raw<Workshop[]>();
	let candidate = $state.raw<Candidate>();
	let pin = $state('');
	let pinAttempt = $state(0);
	let manual = $state(false);
	let confirmForget = $state(false);
	let alive = true;
	let checkedInSession: (() => boolean) | undefined;

	const step = $derived(candidate ? 3 : method ? 2 : 1);
	const [title, hint] = $derived.by<[string, string | undefined]>(() => {
		if (!method) return [t.connect, copy.intro];
		if (!candidate)
			return method === 'search'
				? [copy.choose, copy.chooseHint]
				: [copy.address, afterTransfer ? undefined : copy.addressHint];
		if (candidate.changed) return [copy.blocked, copy.changedHint];
		if (candidate.known) return [copy.known, copy.knownHint];
		if (manual)
			return [
				copy.compare,
				candidate.vps ? copy.compareVps : afterTransfer ? copy.compareServer : copy.compareLocal
			];
		return [copy.pin, copy.pinHint];
	});

	onMount(() => {
		if (direct) addressInput?.focus();
		const unsubscribe = onSessionReset(reset);
		return () => {
			alive = false;
			unsubscribe();
		};
	});

	function clearCandidate() {
		checkedInSession = undefined;
		candidate = undefined;
		pin = '';
		manual = false;
		confirmForget = false;
		error = '';
	}

	function reset() {
		clearCandidate();
		afterTransfer = false;
		method = undefined;
		address = '';
		results = undefined;
	}

	function back() {
		if (busy) return;
		if (candidate) clearCandidate();
		else reset();
	}

	async function run(
		action: 'discover' | 'check' | 'switch' | 'forget',
		operation: (current: () => boolean, record: ReturnType<typeof beginSupport>) => Promise<void>
	) {
		if (busy || !alive) return;
		if (candidate && !checkedInSession?.()) {
			reset();
			return;
		}
		const epoch = sessionEpoch();
		const token = getToken();
		const current = () => alive && epoch === sessionEpoch() && token === getToken();
		const record = beginSupport();
		busy = action;
		error = '';
		try {
			await operation(current, record);
		} catch (reason) {
			if (!current()) return;
			const message = reason instanceof Error ? reason.message : ru.platform.failed;
			if (action === 'switch' && message === 'certificate_changed') {
				clearCandidate();
				record('certificateChanged', undefined, reason);
				error = t.changed + '. ' + t.blocked;
			} else {
				record(action === 'switch' ? 'pairFailed' : 'networkError', undefined, reason);
				error = message;
			}
		} finally {
			if (alive) {
				if (!current()) reset();
				busy = '';
			}
		}
	}

	function search() {
		void run('discover', async (current, record) => {
			method = 'search';
			results = undefined;
			const found = await findWorkshops();
			if (!current()) return;
			results = found;
			record('discover');
		});
	}

	function enterAddress() {
		if (busy) return;
		reset();
		method = 'address';
	}

	function check(value: string) {
		if (!value.trim()) return;
		void run('check', async (current, record) => {
			const checked = await inspectWorkshop(value);
			if (!current()) return;
			checkedInSession = current;
			candidate = checked;
			address = checked.address;
			manual = checked.vps === true || afterTransfer;
			record(checked.changed ? 'certificateChanged' : 'addressChecked', undefined, checked);
		});
	}

	function forgetOld() {
		return run('forget', async (current) => {
			const target = candidate;
			if (!target?.changed) return;
			await forgetWorkshop(target.address, target.code);
			if (current() && candidate === target) clearCandidate();
		});
	}

	function connect() {
		const target = candidate;
		if (!target || target.changed || (!target.known && !manual && !pin)) return;
		void run('switch', async (current, record) => {
			if (!(await settleQueues())) throw new Error(t.unsaved);
			if (!current() || target !== candidate) return;
			record('connectRequested');
			if (target.known) await useWorkshop(target.address, target.code);
			else if (manual) await useWorkshop(target.address, target.code, { manual: true });
			else {
				const digits = pin;
				pin = '';
				pinAttempt++;
				await useWorkshop(target.address, target.code, { pin: digits });
			}
		});
	}
</script>

<WizardStep
	{step}
	total={3}
	{title}
	{hint}
	busy={!!busy}
	onback={method ? back : onback}
	actions={method ? actions : undefined}
>
	{#if !method}
		<fieldset disabled={!!busy}>
			<OptionCard icon={Search} title={t.discover} description={copy.search} onclick={search} />
			<OptionCard
				icon={Link}
				title={copy.paste}
				description={copy.pasteHint}
				onclick={enterAddress}
			/>
		</fieldset>
	{:else if candidate}
		<strong class="address">{candidate.address}</strong>
		{#if candidate.changed}
			<Callout tone="danger" title={t.changed}>{t.blocked}</Callout>
			<ConfirmDialog
				bind:open={confirmForget}
				title={t.forgetTitle}
				description={copy.forget(candidate.address, candidate.code)}
				confirmLabel={t.forgetConfirm}
				onconfirm={forgetOld}
			/>
		{:else}
			{#if !candidate.known && !manual}
				{#key pinAttempt}
					<PairingCode
						label={t.transferCode}
						bind:value={pin}
						disabled={!!busy}
						onenter={connect}
					/>
				{/key}
			{:else if !candidate.known}
				<div class="code">
					<span>{t.code}</span>
					<strong>{candidate.code}</strong>
				</div>
			{/if}
			<p>{copy.restart}</p>
		{/if}
	{:else if method === 'search'}
		{#if busy === 'discover'}
			<p role="status">{copy.searching}</p>
		{:else if results?.length}
			<fieldset disabled={!!busy}>
				{#each results as workshop (workshop.address)}
					<OptionCard
						icon={Server}
						title={workshop.name || workshop.address}
						description={workshop.name ? workshop.address : undefined}
						onclick={() => check(workshop.address)}
					/>
				{/each}
			</fieldset>
		{:else if results}
			<p role="status">{copy.empty}</p>
		{/if}
	{:else}
		<TextInput
			label={t.address}
			bind:ref={addressInput}
			placeholder={copy.placeholder}
			bind:value={address}
			disabled={!!busy}
			oninput={() => (error = '')}
			onenter={() => check(address)}
		/>
		<p>{copy.example}</p>
		<p>{copy.vps}</p>
	{/if}
</WizardStep>

{#snippet actions()}
	{#if candidate?.changed}
		<Button disabled={!!busy} onclick={() => (confirmForget = true)}>{t.forgetOld}</Button>
	{:else if candidate}
		<Button
			variant="primary"
			disabled={!!busy || (!candidate.known && !manual && !pin)}
			busy={busy === 'switch'}
			onclick={connect}
		>
			{!candidate.known && manual ? t.confirm : t.restart}
		</Button>
		{#if !candidate.known && !candidate.vps && !afterTransfer}
			<Button
				disabled={!!busy}
				variant="ghost"
				onclick={() => {
					pin = '';
					error = '';
					manual = !manual;
				}}>{manual ? t.shortCode : t.legacy}</Button
			>
		{/if}
	{:else if method === 'search'}
		<Button icon={Search} busy={busy === 'discover'} disabled={!!busy} onclick={search}
			>{t.discover}</Button
		>
		<Button disabled={!!busy} onclick={enterAddress}>{copy.paste}</Button>
	{:else}
		<Button
			variant="primary"
			disabled={!!busy || !address.trim()}
			busy={busy === 'check'}
			onclick={() => check(address)}>{t.check}</Button
		>
	{/if}
{/snippet}

<style>
	fieldset {
		display: grid;
		gap: var(--space-3);
		border: 0;
		margin: 0;
		padding: 0;
		min-width: 0;
	}
	p {
		margin: 0;
		color: var(--text-2);
	}
	.code {
		display: grid;
		gap: var(--space-1);
		background: var(--surface-2);
		padding: var(--space-3);
		border-radius: var(--radius-md);
	}
	.code strong,
	.address {
		font-family: var(--font-mono);
		user-select: text;
	}
	.code strong {
		font-size: var(--text-xl);
		color: var(--accent-text);
	}
</style>
