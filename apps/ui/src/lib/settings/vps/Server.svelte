<script lang="ts">
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import Clipboard from '@lucide/svelte/icons/clipboard';
	import DatabaseBackup from '@lucide/svelte/icons/database-backup';
	import Globe from '@lucide/svelte/icons/globe';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import Settings from '@lucide/svelte/icons/settings';
	import Users from '@lucide/svelte/icons/users';
	import { onDestroy, untrack } from 'svelte';
	import { onSessionReset, settleQueues } from '#lib/app/session-reset.js';
	import { formatBytes } from '#lib/format/bytes.js';
	import { formatFull } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { vps, type VpsStatus } from '#lib/platform/vps.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Section from '#lib/ui/Section.svelte';
	import KeyValue from '#lib/ui/KeyValue.svelte';
	import ProgressBar from '#lib/ui/ProgressBar.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { errorCode, vpsError } from './errors.js';
	import Wizard from './Wizard.svelte';

	let {
		status,
		firstRun = false,
		connecting = false,
		archived = false,
		onbusy,
		oncancel
	}: {
		status: VpsStatus;
		firstRun?: boolean;
		connecting?: boolean;
		archived?: boolean;
		onbusy?: (value: boolean) => void;
		oncancel: () => void;
	} = $props();

	const t = ru.vps;
	const bridge = untrack(() => vps(firstRun));
	let current = $derived(status);
	let management = $state(untrack(() => !status.remembered));
	const id = $derived(current.operation_id);
	const ready = $derived(current.stage === 'ready');
	const paused = $derived(current.stage === 'paused');
	const running = $derived(!ready && !paused);
	const unknown = $derived(paused && current.problem === 'status_unknown');
	const needsOwner = $derived(paused && firstRun && current.problem === 'missing_admin');
	const needsSsh = $derived(
		paused &&
			[
				'needs_connection',
				'store_locked',
				'ssh_unreachable',
				'password_rejected',
				'key_only',
				'key_locked',
				'key_invalid',
				'key_rejected',
				'key_enrollment',
				'agent_unavailable',
				'sudo_required',
				'sudo_denied',
				'ssh_forwarding',
				'host_changed',
				'host_unknown'
			].includes(errorCode(current.problem))
	);
	let busy = $state('');
	let error = $state('');
	let note = $state('');
	let denied = $state(false);
	let confirmForget = $state(false);
	let confirmRestart = $state(false);
	let confirmUpgrade = $state(false);
	let confirmReturn = $state(false);
	let editing = $state(false);
	let manualCopy = $state(false);
	let exported = $state(false);
	let connectingNow = $state(false);
	let auto = $state(true);
	let alive = true;

	$effect(() => {
		onbusy?.(!!busy || connectingNow || editing);
	});

	function clear() {
		denied = true;
		alive = false;
	}
	const unsubscribe = onSessionReset(clear);
	onDestroy(() => {
		onbusy?.(false);
		unsubscribe();
		clear();
	});

	type Change =
		| 'publish'
		| 'resume'
		| 'cancel'
		| 'forget'
		| 'recheck'
		| 'restart'
		| 'backup'
		| 'status'
		| 'verify'
		| 'upgrade';

	async function run(action: string, operation: () => Promise<void>) {
		if (!alive || busy || connectingNow) return;
		busy = action;
		error = '';
		note = '';
		manualCopy = false;
		try {
			await operation();
		} catch (reason) {
			const code = errorCode(reason);
			if (code === 'denied') clear();
			else if (action === 'resume') current = { ...current, stage: 'paused', problem: code };
			error = vpsError(reason);
		} finally {
			busy = '';
		}
	}

	function change(action: Change) {
		return run(action, async () => {
			if (['restart', 'resume', 'upgrade', 'backup'].includes(action) && !(await settleQueues())) {
				error = ru.network.unsaved;
				return;
			}
			if (!alive) return;
			const expected = current.update_version;
			const result = await bridge[action](id);
			if (!alive) return;
			if (result === null && (action === 'cancel' || action === 'forget')) {
				oncancel();
			} else if (result === null || (action === 'status' && result.operation_id !== id)) {
				current = { ...current, stage: 'paused', problem: 'status_unknown' };
			} else if (result.operation_id === id) {
				current = result;
				if (action === 'verify' && !current.problem) note = t.verified;
				if (
					action === 'upgrade' &&
					current.stage === 'ready' &&
					!current.problem &&
					current.version !== expected
				)
					error = t.upgradeFailed;
			} else throw new Error('wrong_server');
		});
	}

	function connect(action: 'connect' | 'returnLocal' = 'connect') {
		auto = false;
		return run(action, async () => {
			if (!(await settleQueues())) {
				error = ru.network.unsaved;
				return;
			}
			if (!alive) return;
			await bridge[action](id);
			connectingNow = true;
		});
	}

	// Опрос состояния не запускает установку. Перезапуск после успешного перехода — один раз.
	$effect(() => {
		if (denied || busy || connectingNow) return;
		if (running) {
			const timer = setTimeout(() => void change('status'), error ? 4000 : 1000);
			return () => clearTimeout(timer);
		}
		if (connecting && ready && auto && !current.problem && !error) {
			const timer = setTimeout(() => void connect(), 1500);
			return () => clearTimeout(timer);
		}
	});

	function copy(invitation: string) {
		void run('copy', async () => {
			try {
				await navigator.clipboard.writeText(invitation);
				note = t.copied;
			} catch {
				manualCopy = true;
			}
		});
	}

	function saveCertificate() {
		void run('export', async () => {
			exported = await bridge.exportCertificate(id);
		});
	}

	function downloadBackup() {
		void run('download', async () => {
			if (await bridge.download(id)) note = t.downloaded;
		});
	}
</script>

<div class="server">
	{#if denied}
		<Callout tone="danger">{t.errors.denied}</Callout>
	{:else if connectingNow && !connecting}
		<p role="status">{t.returnStarted}</p>
	{:else if editing}
		<Wizard
			{firstRun}
			profile={needsOwner ? undefined : current}
			initialIp={needsOwner ? current.ip : undefined}
			oncancel={() => (editing = false)}
			onconfigured={(updated) => {
				current = updated;
				error = '';
				note = '';
				editing = false;
			}}
		/>
	{:else}
		<div class="row heading">
			<h2>{connecting || !ready ? t.stage[current.stage] : t.server}</h2>
			{#if ready && !connecting}
				<div class="row">
					{#if current.update_version && current.update_version !== current.version}
						<Button
							disabled={!!busy}
							busy={busy === 'upgrade'}
							onclick={() => (confirmUpgrade = true)}>{t.upgrade}</Button
						>
					{/if}
					<Button
						size="sm"
						icon={RefreshCw}
						disabled={!!busy}
						busy={busy === 'recheck'}
						onclick={() => void change('recheck')}>{t.check}</Button
					>
				</div>
			{/if}
		</div>
		<KeyValue
			items={[
				{ label: t.ip, value: current.ip },
				...(current.version ? [{ label: ru.updates.serverVersion, value: current.version }] : []),
				...(current.free_bytes != null
					? [{ label: t.free, value: formatBytes(current.free_bytes) }]
					: [])
			]}
		/>
		{#if running && current.sent_bytes != null && current.total_bytes}
			<ProgressBar
				label={t.stage[current.stage]}
				value={current.sent_bytes}
				max={current.total_bytes}
			/>
			<p>
				{ru.updates.progress(formatBytes(current.sent_bytes), formatBytes(current.total_bytes))}
			</p>
		{/if}
		{#if error || current.problem}<SupportJournal section="vps" />
			<Callout tone="danger"
				>{error || (needsOwner ? t.ownerRetryHint : vpsError(current.problem))}</Callout
			>
			{#if running}<p role="status">{t.reconnecting}</p>{/if}
		{/if}
		{#if !ready}
			<div class="row">
				{#if unknown}
					<Button
						disabled={!!busy}
						busy={busy === 'status'}
						variant="primary"
						onclick={() => void change('status')}>{t.checkStatus}</Button
					>
					<Button disabled={!!busy} onclick={oncancel}>{ru.network.cancelTransfer}</Button>
				{:else}
					{#if needsOwner || needsSsh}
						<Button disabled={!!busy} variant="primary" onclick={() => (editing = true)}
							>{needsOwner ? t.reenterOwner : t.loginSsh}</Button
						>
					{:else if paused}<Button
							disabled={!!busy}
							busy={busy === 'resume'}
							variant="primary"
							onclick={() => void change('resume')}>{t.resume}</Button
						>{/if}
					<Button disabled={!!busy} busy={busy === 'cancel'} onclick={() => void change('cancel')}
						>{t.stop}</Button
					>
				{/if}
			</div>
		{:else if connecting}
			<p>{t.opening}</p>
			<div>
				<Button
					disabled={!!busy || connectingNow}
					variant="primary"
					busy={busy === 'connect' || connectingNow}
					onclick={() => void connect()}>{t.open}</Button
				>
			</div>
		{:else}
			{#if note}<Callout tone="success">{note}</Callout>{/if}
			<div class="section">
				<Section title={t.sharing} icon={Users} region>
					{#if current.published}
						<div class="row heading">
							<KeyValue
								items={[
									...(current.address ? [{ label: t.address, value: current.address }] : []),
									...(current.code ? [{ label: ru.network.code, value: current.code }] : [])
								]}
							/>
							{#if current.invitation}
								{@const invitation = current.invitation}
								<Button
									variant="primary"
									disabled={!!busy}
									icon={Clipboard}
									onclick={() => copy(invitation)}>{t.copy}</Button
								>
							{/if}
						</div>
						{#if current.invitation && manualCopy}<TextInput
								readonly
								label={t.copyFailed}
								value={current.invitation}
							/>{/if}
						<Disclosure title={t.browser} icon={Globe} inset>
							<p>{t.certHint}</p>
							<div>
								<Button disabled={!!busy} busy={busy === 'export'} onclick={saveCertificate}
									>{t.certificate}</Button
								>
							</div>
							{#if exported}
								<Callout tone="success">{t.certSaved}</Callout>
								{#each t.certSteps as step (step)}<p>{step}</p>{/each}
							{/if}
						</Disclosure>
					{:else}
						<p>{t.privateClient}</p>
						<div>
							<Button
								disabled={!!busy}
								busy={busy === 'publish'}
								onclick={() => void change('publish')}>{t.enable}</Button
							>
						</div>
					{/if}
				</Section>
			</div>
			<div class="section">
				<Section title={t.backups} icon={DatabaseBackup} region>
					<KeyValue
						items={[
							{
								label: t.latest,
								value: current.backup_at ? formatFull(current.backup_at) : t.noBackup
							}
						]}
					/>
					<p>{t.backupHint}</p>
					<div class="row">
						<Button disabled={!!busy} busy={busy === 'backup'} onclick={() => void change('backup')}
							>{t.backup}</Button
						>
						{#if current.backup_at}
							<Button
								disabled={!!busy}
								busy={busy === 'verify'}
								onclick={() => void change('verify')}>{t.verifyBackup}</Button
							>
							<Button disabled={!!busy} busy={busy === 'download'} onclick={downloadBackup}
								>{t.downloadBackup}</Button
							>
						{/if}
					</div>
				</Section>
			</div>
			<div class="section">
				<Disclosure
					title={t.manage}
					icon={Settings}
					meta={t.manageHint}
					inset
					bind:expanded={management}
				>
					<div class="row">
						<Button disabled={!!busy} onclick={() => (editing = true)}
							>{current.remembered ? t.changeSsh : t.loginSsh}</Button
						>
						<Button
							disabled={!!busy}
							busy={busy === 'restart'}
							onclick={() => (confirmRestart = true)}>{t.restart}</Button
						>
						{#if current.remembered && current.published}
							<Button
								disabled={!!busy}
								busy={busy === 'forget'}
								onclick={() => (confirmForget = true)}>{t.forget}</Button
							>
						{/if}
					</div>
					{#if !firstRun}
						{#if archived}<p>{t.archived}</p>{/if}
						<div>
							<Button
								disabled={!!busy}
								busy={busy === 'returnLocal'}
								onclick={() => (confirmReturn = true)}>{t.returnLocal}</Button
							>
						</div>
					{/if}
				</Disclosure>
			</div>
			{#if confirmReturn}
				<ConfirmDialog
					bind:open={confirmReturn}
					title={t.returnTitle}
					description={t.returnHint}
					confirmLabel={t.returnConfirm}
					onconfirm={() => connect('returnLocal')}
				/>
			{/if}
			{#if confirmUpgrade && current.update_version}
				<ConfirmDialog
					bind:open={confirmUpgrade}
					title={t.upgradeTitle}
					description={t.upgradeHint(current.update_version)}
					confirmLabel={t.upgradeConfirm}
					onconfirm={() => change('upgrade')}
				/>
			{/if}
			{#if confirmRestart}
				<ConfirmDialog
					bind:open={confirmRestart}
					title={t.restartTitle}
					description={t.restartHint}
					confirmLabel={t.restart}
					onconfirm={() => change('restart')}
				/>
			{/if}
			{#if confirmForget}
				<ConfirmDialog
					bind:open={confirmForget}
					title={t.forgetTitle}
					description={t.forgetHint}
					confirmLabel={t.forget}
					onconfirm={() => change('forget')}
				/>
			{/if}
		{/if}
	{/if}
</div>

<style>
	.server {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
		overflow-wrap: anywhere;
		user-select: text;
	}
	h2,
	p {
		margin: 0;
	}
	h2 {
		font-size: var(--text-lg);
		font-weight: 600;
	}
	p {
		color: var(--text-2);
	}
	.section {
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
	}
	.heading {
		justify-content: space-between;
	}
	.row {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
