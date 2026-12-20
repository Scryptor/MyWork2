<script lang="ts">
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import Clipboard from '@lucide/svelte/icons/clipboard';
	import DatabaseBackup from '@lucide/svelte/icons/database-backup';
	import Globe from '@lucide/svelte/icons/globe';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import Settings from '@lucide/svelte/icons/settings';
	import Users from '@lucide/svelte/icons/users';
	import { onDestroy, untrack } from 'svelte';
	import Access from './Access.svelte';
	import Facts from './Facts.svelte';
	import { canInvite, permitted, mayChange, knownActions } from './access.svelte.js';
	import { onSupportReset, operationOf, resetSupport, trace } from '#lib/support/journal.js';
	import { settleQueues } from '#lib/app/session-reset.js';
	import { formatBytes } from '#lib/format/bytes.js';
	import { formatFull } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { vps, type Selection, type VpsStatus } from '#lib/platform/vps.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Section from '#lib/ui/Section.svelte';
	import KeyValue from '#lib/ui/KeyValue.svelte';
	import ProgressBar from '#lib/ui/ProgressBar.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { errorCode, problemText, stagingInspectionFailed, vpsError } from './errors.js';
	import Wizard from './Wizard.svelte';

	let {
		status,
		firstRun = false,
		connecting = false,
		archived = false,
		onbusy,
		onreturn,
		oncancel
	}: {
		status: VpsStatus;
		firstRun?: boolean;
		connecting?: boolean;
		archived?: boolean;
		onbusy?: (value: boolean) => void;
		onreturn?: () => void;
		oncancel: () => void;
	} = $props();

	const t = ru.vps;
	const bridge = untrack(() => vps(firstRun));
	let current = $derived(status);
	let management = $state(untrack(() => !status.remembered));
	const id = $derived(current.operation_id);
	const ready = $derived(current.stage === 'ready');
	const paused = $derived(current.stage === 'paused');
	const running = $derived(['preparing', 'transferring', 'checking'].includes(current.stage));
	const problem = $derived(current.problem ? errorCode(current.problem) : null);
	const issueStage = $derived(current.issue?.stage);
	const needsReview = $derived(
		paused &&
			!!issueStage &&
			['port', 'ownership', 'approval', 'docker', 'disk'].includes(issueStage)
	);
	const reinspect = $derived(
		needsReview && current.can_reinspect === true && !current.verify_staging
	);
	const verifyStaging = $derived(
		(needsReview || (paused && stagingInspectionFailed(current))) &&
			current.verify_staging === true &&
			!current.can_reinspect
	);
	const unknown = $derived(
		!ready &&
			((!running && !paused) ||
				(current.actions !== undefined && !knownActions(current.actions)) ||
				(problem && ['unknown', 'status_unknown', 'denied'].includes(problem)) ||
				(problem === 'wrong_server' &&
					!(
						issueStage === 'approval' &&
						current.issue?.code === 'changed' &&
						(reinspect || verifyStaging)
					)) ||
				(!reinspect &&
					!verifyStaging &&
					((current.issue &&
						!['prepare', 'transfer', 'install', 'activate', 'reset'].includes(
							current.issue.stage
						)) ||
						problem === 'occupied' ||
						current.can_reinspect ||
						current.verify_staging)))
	);
	let busy = $state('');
	let attempt = $state<string>();
	const uncertain = $derived(current.problem === 'retry' || current.problem === 'status_unknown');
	const trusted = $derived(permitted(current));
	let now = $state(Date.now());
	const invite = $derived(canInvite(current, now) && busy !== 'https');
	$effect(() => {
		const expires = current.certificate_expires;
		if (expires == null || !current.published) return;
		// Таймер браузера ограничен 32-битным интервалом. Запросов к VPS здесь нет.
		let timer: ReturnType<typeof setTimeout>;
		function schedule(end: number) {
			const remaining = end - Date.now();
			if (remaining > 0) timer = setTimeout(() => schedule(end), Math.min(remaining, 2147483647));
			else now = Date.now();
		}
		schedule(expires * 1000);
		return () => clearTimeout(timer);
	});
	const needsOwner = $derived(paused && firstRun && current.problem === 'missing_admin');
	const needsSsh = $derived(
		paused &&
			[
				'needs_connection',
				'store_locked',
				'ssh_unreachable',
				'sftp_unavailable',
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
	let error = $state('');
	let note = $state('');
	let denied = $state(false);
	type Confirmation = 'forget' | 'restart' | 'upgrade' | 'returnLocal';
	let pending = $state.raw<{ status: VpsStatus; action: Confirmation }>();
	const confirmed = $derived(pending?.status === current ? pending.action : undefined);
	function ask(action: Confirmation) {
		if (alive && !busy && trusted && ready) pending = { status: current, action };
	}
	function dismiss(open: boolean) {
		if (!open) pending = undefined;
	}
	let editing = $state(false);
	let manualCopy = $state(false);
	let exported = $state(false);
	let connectingNow = $state(false);
	let switchingToSsh = $state<string>();
	const sshRestart = $derived(
		ready &&
			(switchingToSsh === id || (current.route === 'ssh' && current.ssh_restart_required === true))
	);
	let auto = $state(true);
	let alive = true;

	$effect(() => {
		onbusy?.(!!busy || connectingNow || editing);
	});

	function clear() {
		denied = true;
		editing = false;
		pending = undefined;
		alive = false;
	}
	const unsubscribe = onSupportReset(clear);
	onDestroy(() => {
		onbusy?.(false);
		unsubscribe();
		clear();
	});

	type Change =
		| 'resume'
		| 'cancel'
		| 'forget'
		| 'recheck'
		| 'restart'
		| 'backup'
		| 'status'
		| 'verify'
		| 'upgrade';

	function invalidate(code: string, operation?: string) {
		error = note = '';
		manualCopy = exported = false;
		attempt = operation;
		current = {
			...current,
			problem: code === 'unknown' ? 'retry' : code,
			issue: null,
			review_id: null,
			actions: ['diagnose'],
			published: false,
			address: null,
			invitation: null,
			code: null,
			ssh_checked: false,
			workstation: 'unchecked',
			https: null,
			inspection: null,
			support_id: operation,
			previous_support_id: current.support_id
		};
	}

	async function run(action: string, operation: () => Promise<void>) {
		if (!alive || busy || connectingNow) return;
		const before = current;
		busy = action;
		attempt = undefined;
		error = '';
		note = '';
		manualCopy = false;
		try {
			await operation();
		} catch (reason) {
			if (!alive || before !== current) return;
			attempt = operationOf(reason);
			// После отправки команды остановки итог может быть неизвестен.
			// Только новый вход до отправки команды даёт такую гарантию.
			const beforeStop =
				action === 'returnLocal' &&
				reason instanceof Error &&
				reason.message.startsWith('return_access:');
			const code = errorCode(beforeStop ? reason.message.slice('return_access:'.length) : reason);
			if (code === 'denied') clear();
			else if (
				action === 'https' ||
				action === 'copy' ||
				action === 'recheck' ||
				code === 'wrong_server' ||
				code === 'occupied' ||
				(ready && ['retry', 'host_changed', 'host_unknown', 'unknown'].includes(code))
			) {
				invalidate(code, attempt);
			} else if (action === 'resume') current = { ...current, stage: 'paused', problem: code };
			if (beforeStop) {
				management = true;
				const detail =
					code === 'sudo_required' || code === 'sudo_denied'
						? t.returnSudo
						: code === 'store_locked'
							? t.returnStorage
							: code === 'key_locked'
								? t.returnIssues.key_locked
								: vpsError(code);
				error = t.returnBlocked(detail, before.remembered ? t.changeSsh : t.loginSsh);
			} else error = vpsError(reason);
		} finally {
			busy = '';
		}
	}

	async function access(value: Selection) {
		function blocked(reason: string) {
			trace(
				'vps',
				'Команда HTTPS не отправлена · ' + value.kind + ' · ' + reason,
				false,
				operationOf(value)
			);
		}
		if (!alive) return;
		if (busy || connectingNow) return blocked('выполняется другая операция');
		if (
			value.kind !== 'diagnose' &&
			(!mayChange(current, value.kind) || value.review_id !== current.review_id)
		)
			return blocked('подтверждение устарело');
		const before = current;
		return run('https', async () => {
			const switchRoute = value.kind === 'open_ssh';
			if (switchRoute && !(await settleQueues())) {
				error = ru.network.unsaved;
				if (alive) blocked(error);
				return;
			}
			if (!alive) return;
			if (before !== current) return blocked('состояние сервера изменилось');
			const result = await bridge.https(id, value);
			if (!alive || before !== current) return;
			if (
				result?.operation_id !== before.operation_id ||
				result.ip !== before.ip ||
				result.stage !== 'ready'
			)
				throw new Error('wrong_server');
			if (switchRoute) {
				if (result.route !== 'ssh' || !result.ssh_checked) throw new Error('wrong_server');
				// Текущее окно продолжает работать через прежнее реле до перезапуска.
				switchingToSsh = id;
				await bridge.connect(id);
				if (alive && before === current) connectingNow = true;
				return;
			}
			current = result;
			exported = false;
		});
	}

	function change(action: Change) {
		if (
			action === 'resume' &&
			(!paused ||
				problem === 'setup_superseded' ||
				unknown ||
				reinspect ||
				verifyStaging ||
				needsOwner ||
				needsSsh)
		)
			return;
		if (action === 'cancel' && (ready || unknown || current.can_cancel === false)) return;
		const before = current;
		if (
			['restart', 'upgrade', 'forget', 'backup', 'verify', 'recheck'].includes(action) &&
			(!ready || !trusted)
		)
			return;
		return run(action, async () => {
			if (['restart', 'resume', 'upgrade', 'backup'].includes(action) && !(await settleQueues())) {
				error = ru.network.unsaved;
				return;
			}
			if (!alive || before !== current) return;
			const expected = current.update_version;
			const result = await bridge[action](id);
			if (!alive || before !== current) return;
			if (result === null && (action === 'cancel' || action === 'forget')) {
				oncancel();
			} else if (result === null || (action === 'status' && result.operation_id !== id)) {
				current = { ...current, stage: 'paused', problem: 'status_unknown' };
			} else if (result.operation_id === id && result.ip === current.ip) {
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
		const before = current;
		if (!ready || (action === 'returnLocal' && !trusted)) return;
		auto = false;
		return run(action, async () => {
			if (!(await settleQueues())) {
				error = ru.network.unsaved;
				return;
			}
			if (!alive || before !== current) return;
			await bridge[action](id);
			if (!alive || before !== current) return;
			connectingNow = true;
			if (action === 'returnLocal') {
				onreturn?.();
				resetSupport();
			}
		});
	}

	// Опрос состояния не запускает установку. Перезапуск после успешного перехода — один раз.
	$effect(() => {
		if (denied || busy || connectingNow) return;
		if (running && !unknown) {
			const timer = setTimeout(() => void change('status'), error ? 4000 : 1000);
			return () => clearTimeout(timer);
		}
		if (connecting && ready && !sshRestart && auto && !current.problem && !error) {
			const timer = setTimeout(() => void connect(), 1500);
			return () => clearTimeout(timer);
		}
	});

	function copy() {
		const before = current;
		void run('copy', async () => {
			const fresh = await bridge.status();
			if (!alive || before !== current) return;
			if (
				fresh?.operation_id !== before.operation_id ||
				fresh.ip !== before.ip ||
				fresh.stage !== 'ready'
			)
				throw new Error('wrong_server');
			current = fresh;
			now = Date.now();
			if (!fresh.invitation || !canInvite(fresh, now) || fresh.invitation !== before.invitation) {
				error = 'Приглашение изменилось или больше недоступно. Проверьте HTTPS ещё раз.';
				return;
			}
			try {
				await navigator.clipboard.writeText(fresh.invitation);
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
	{:else if sshRestart}
		<p role="status">
			{connectingNow || busy
				? 'Перезапускаем MyWork для подключения по SSH…'
				: 'Выбран SSH. Чтобы сменить подключение, перезапустите MyWork.'}
		</p>
		{#if error}<Callout tone="danger">{error}</Callout>{/if}
		{#if !connectingNow && !busy}<Button onclick={() => void connect()}>{t.open}</Button>{/if}
	{:else if connectingNow && !connecting}<p role="status">{t.returnStarted}</p>
	{:else if editing}
		<Wizard
			{firstRun}
			profile={needsOwner || reinspect ? undefined : current}
			initialIp={needsOwner || reinspect ? current.ip : undefined}
			ontrustlost={ready ? invalidate : undefined}
			ondenied={clear}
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
			<h2>
				{connecting || !ready
					? running || ready || paused
						? t.stage[current.stage]
						: t.stage.paused
					: t.server}
			</h2>
			{#if ready && !connecting && trusted}
				<div class="row">
					{#if current.update_version && current.update_version !== current.version}
						<Button disabled={!!busy} busy={busy === 'upgrade'} onclick={() => ask('upgrade')}
							>{t.upgrade}</Button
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
		{#if ready && current.ssh_checked && current.route === 'ssh' && !uncertain}<p>
				Подключение по SSH проверено. Можно работать с мастерской.
			</p>{/if}
		{#if error || current.problem || current.issue || unknown}
			<Callout tone="danger"
				>{error ||
					(needsOwner
						? t.ownerRetryHint
						: problemText(current, ready && !!current.published, verifyStaging) ||
							t.errors.status_unknown)}</Callout
			>
			{#if attempt && attempt !== current.support_id}<SupportJournal
					section="vps"
					attempt={{ operation: attempt }}
				/>{/if}
			{#if running}<p role="status">{t.reconnecting}</p>{/if}
		{/if}
		{#if !running || current.problem || error}<Facts result={current} status={current} />{/if}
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
					{#if reinspect || verifyStaging || needsOwner || needsSsh}
						<Button disabled={!!busy} variant="primary" onclick={() => (editing = true)}
							>{reinspect || verifyStaging
								? t.reinspect
								: needsOwner
									? t.reenterOwner
									: t.loginSsh}</Button
						>
					{:else if paused && problem !== 'setup_superseded'}<Button
							disabled={!!busy}
							busy={busy === 'resume'}
							variant="primary"
							onclick={() => void change('resume')}>{t.resume}</Button
						>{/if}
					{#if current.can_cancel !== false}
						<Button disabled={!!busy} busy={busy === 'cancel'} onclick={() => void change('cancel')}
							>{t.stop}</Button
						>
					{/if}
				{/if}
			</div>
		{:else if connecting}
			<p>
				{t.opening}
				{current.problem && current.ssh_checked
					? 'После входа откройте «Настройки → Сеть → Мой сервер» и проверьте доступ коллег.'
					: ''}
			</p>
			{#if !current.remembered}<p>{t.nextSsh}</p>{/if}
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
					{#if invite}
						<div class="row heading">
							<KeyValue
								items={[
									...(current.address ? [{ label: t.address, value: current.address }] : []),
									...(current.code ? [{ label: ru.network.code, value: current.code }] : [])
								]}
							/>
							{#if current.invitation}
								<Button variant="primary" disabled={!!busy} icon={Clipboard} onclick={copy}
									>{t.copy}</Button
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
					{/if}
					{#key current}
						<Access status={current} busy={!!busy} {uncertain} submit={access} />
					{/key}
				</Section>
			</div>
			{#if trusted}<div class="section">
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
							<Button
								disabled={!!busy}
								busy={busy === 'backup'}
								onclick={() => void change('backup')}>{t.backup}</Button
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
			{/if}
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
						{#if trusted}
							<Button disabled={!!busy} busy={busy === 'restart'} onclick={() => ask('restart')}
								>{t.restart}</Button
							>
						{/if}
						{#if current.remembered && invite && current.route === 'https'}
							<Button disabled={!!busy} busy={busy === 'forget'} onclick={() => ask('forget')}
								>{t.forget}</Button
							>
						{/if}
					</div>
					{#if !firstRun && trusted}
						{#if current.return_issue}<Callout tone="warning"
								>{t.returnIssues[current.return_issue]}</Callout
							>{/if}
						{#if archived}<p>{t.archived}</p>{/if}
						<div>
							<Button
								disabled={!!busy}
								busy={busy === 'returnLocal'}
								onclick={() => ask('returnLocal')}>{t.returnLocal}</Button
							>
						</div>
					{/if}
				</Disclosure>
			</div>
			{#if confirmed === 'returnLocal'}
				<ConfirmDialog
					bind:open={() => !!confirmed, dismiss}
					title={t.returnTitle}
					description={t.returnHint}
					confirmLabel={t.returnConfirm}
					onconfirm={() => connect('returnLocal')}
				/>
			{/if}
			{#if confirmed === 'upgrade' && current.update_version}
				<ConfirmDialog
					bind:open={() => !!confirmed, dismiss}
					title={t.upgradeTitle}
					description={t.upgradeHint(current.update_version)}
					confirmLabel={t.upgradeConfirm}
					onconfirm={() => change('upgrade')}
				/>
			{/if}
			{#if confirmed === 'restart'}
				<ConfirmDialog
					bind:open={() => !!confirmed, dismiss}
					title={t.restartTitle}
					description={t.restartHint}
					confirmLabel={t.restart}
					onconfirm={() => change('restart')}
				/>
			{/if}
			{#if confirmed === 'forget'}
				<ConfirmDialog
					bind:open={() => !!confirmed, dismiss}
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
	.server :global(button.btn) {
		max-width: 100%;
		height: auto;
		min-height: var(--control-md);
		white-space: normal;
	}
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
