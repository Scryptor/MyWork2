<!-- Один выбор рабочего места до входа и в настройках. Хостом управляет только вошедший администратор. -->
<script lang="ts">
	import Smartphone from '@lucide/svelte/icons/smartphone';
	import Camera from '@lucide/svelte/icons/camera';
	import Laptop from '@lucide/svelte/icons/laptop';
	import Monitor from '@lucide/svelte/icons/monitor';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import DesktopInvite from './DesktopInvite.svelte';
	import PairingCode from '#lib/mobile/PairingCode.svelte';
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import { beginSupport, recordSupport } from '#lib/support/journal.js';
	import QrCode from '@lucide/svelte/icons/qr-code';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import MobileTicketPanel from '#lib/mobile/MobileTicketPanel.svelte';
	import { lanIps } from '#lib/mobile/address.js';
	import { plainNetwork } from '#lib/mobile/transport.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Search from '@lucide/svelte/icons/search';
	import Server from '@lucide/svelte/icons/server';
	import { onMount, tick } from 'svelte';
	import type { TransferReport } from '$api/TransferReport';
	import type { Role } from '$api/Role';
	import { signInAgain } from '#lib/api/client.js';
	import { getToken } from '#lib/api/session.js';
	import { listRoles } from '#lib/api/users.js';
	import { queueLoginNotice } from '#lib/app/login-notice.js';
	import { sessionEpoch, settleQueues } from '#lib/app/session-reset.js';
	import { ru } from '#lib/i18n/ru.js';
	import {
		findWorkshops,
		prepareTransfer,
		forgetWorkshop,
		inspectWorkshop,
		leaveWorkshop,
		setHost,
		status,
		useWorkshop,
		type Candidate,
		type NetworkStatus,
		type Workshop,
		type WorkshopProof
	} from '#lib/platform/network.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import { vps, type VpsStatus } from '#lib/platform/vps.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import OptionCard from '#lib/ui/OptionCard.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import PhoneAccess from './PhoneAccess.svelte';
	import UserAddDialog from './UserAddDialog.svelte';
	import VpsWizard from './vps/Wizard.svelte';
	import VpsServer from './vps/Server.svelte';
	import { vpsError } from './vps/errors.js';

	let {
		manage = false,
		openMode = false,
		settings = false,
		version,
		username,
		onstatus
	}: {
		manage?: boolean;
		openMode?: boolean;
		settings?: boolean;
		version?: string;
		username?: string;
		onstatus?: (status: NetworkStatus) => void;
	} = $props();

	const t = ru.network;
	const desktop = isTauri();
	type Stage = 'home' | 'share' | 'phone' | 'join' | 'server';
	let stage = $state<Stage>('home');
	let goal = $state<'login' | 'photo'>();
	let manual = $state(false);
	let pin = $state('');
	let pinAttempt = $state(0);
	let confirmStop = $state(false);
	let step = $state<HTMLDivElement>();
	let connection = $state.raw<NetworkStatus>();
	const guided = $derived(settings && desktop);
	const currentPhone = $derived(
		connection?.mode === 'host' && (connection.phone || connection.http || connection.phone_problem)
	);

	function clearCandidate() {
		candidate = undefined;
		pin = '';
		manual = false;
	}
	function selectStage(next: Stage) {
		if (busy || serverBusy) return;
		const reload = stage === 'server' && next === 'home';
		stage = next;
		error = phoneError = address = '';
		results = undefined;
		forget = false;
		clearCandidate();
		goal = undefined;
		if (next === 'server') recordSupport('vpsOpen');
		if (reload) loadStatus();
		void tick().then(() => step?.focus());
	}
	const plain = !desktop && plainNetwork();
	const phoneLogin = $derived(
		connection?.mode === 'host' &&
			(connection.phone ?? (connection.http?.photos_only ? null : connection.http))
	);
	const showLogin = $derived(
		!desktop ||
			(stage === 'phone' &&
				(connection?.mode === 'host'
					? goal !== 'photo' && (currentPhone || !manage || !goal)
					: connection?.mode === 'client' && !connection.vps_private))
	);
	const mainAddress = $derived(
		connection?.mode === 'host' &&
			(!phoneLogin || !lanIps(connection.addresses).includes(phoneLogin.ip))
	);
	let phoneError = $state('');
	let address = $state('');
	let forget = $state(false);
	let confirmForget = $state(false);
	let error = $state('');
	let busy = $state('');
	let results = $state.raw<Workshop[]>();
	let candidate = $state.raw<Candidate>();
	let roles = $state.raw<Role[]>([]);
	let adding = $state(false);
	let transfer = $state(false);
	let wizard = $state(false);
	let server = $state.raw<VpsStatus | null>(null);
	let serverBusy = $state(false);
	const vpsOwner = $derived(settings && manage && !openMode);
	const archived = $derived(connection?.mode === 'client' && connection.vps_archived === true);
	const managedVps = $derived(vpsOwner && !!server && connection?.mode === 'client');
	const editingVps = $derived(vpsOwner && (wizard || (!!server && connection?.mode !== 'client')));
	let pairing = $state(false);
	let prepared = $state.raw<[string, TransferReport] | null>(null);
	let verified = $state(false);

	function prepare() {
		void run('transfer', async () => {
			if (!(await settleQueues())) throw new Error(t.unsaved);
			prepared = await prepareTransfer();
		});
	}

	let addressInput = $state<HTMLInputElement | null>(null);

	async function proceed() {
		if (!prepared || !verified) return;
		closeTransfer();
		stage = 'join';
		await tick();
		addressInput?.focus();
	}

	function closeTransfer() {
		prepared = null;
		verified = false;
		transfer = false;
		error = '';
	}

	async function run(
		action: string,
		operation: (record: ReturnType<typeof beginSupport>) => Promise<void>
	) {
		if (busy) return;
		busy = action;
		const record = beginSupport();
		error = '';
		phoneError = '';
		try {
			await operation(record);
		} catch (e) {
			const message = e instanceof Error ? e.message : ru.platform.failed;
			if (action === 'switch' && message === 'certificate_changed') {
				clearCandidate();
				record('certificateChanged');
				error = t.changed + '. ' + t.blocked;
				return;
			}
			record(
				action === 'phone' && stage === 'phone'
					? 'phoneError'
					: action === 'switch'
						? 'pairFailed'
						: 'networkError'
			);
			if (action === 'phone') phoneError = message;
			else error = message;
		} finally {
			busy = '';
		}
	}

	function loadStatus() {
		if (desktop)
			void run('load', async (record) => {
				connection = await status();
				record('networkOpen');
				onstatus?.(connection);
				if (vpsOwner && getToken()) {
					try {
						server = await vps().status();
						if (server && (connection.mode !== 'client' || server.stage !== 'ready'))
							stage = 'server';
					} catch (reason) {
						error = vpsError(reason);
					}
				}
			});
	}
	onMount(loadStatus);

	function closeVps() {
		wizard = false;
		server = null;
	}

	function createAdmin() {
		void run('admin', async () => {
			roles = (await listRoles()).filter(
				(role) =>
					role.permissions.includes('settings_manage') && role.permissions.includes('users_manage')
			);
			if (!roles.length) throw new Error(t.noRole);
			adding = true;
		});
	}

	function stopHost() {
		void run('host', async (record) => {
			connection = await setHost(null);
			record('hostStopped');
			candidate = undefined;
		});
	}

	function phoneAction(operation: () => Promise<NetworkStatus | void>) {
		void run('phone', async (record) => {
			const updated = await operation();
			if (updated) {
				if (connection?.mode === 'local' && updated.mode === 'host') record('hostStarted');
				if (stage === 'phone') record('phoneConfigured');
				if (stage === 'phone' && updated.mode === 'host' && !updated.phone && !updated.http)
					goal = undefined;
				connection = updated;
				candidate = undefined;
			}
		});
	}

	function search() {
		void run('discover', async (record) => {
			results = undefined;
			clearCandidate();
			results = await findWorkshops();
			record('discover');
		});
	}

	function check(value: string) {
		void run('check', async (record) => {
			clearCandidate();
			address = value;
			candidate = await inspectWorkshop(value);
			address = candidate.address;
			manual = candidate.vps === true;
			results = undefined;
			record(candidate.changed ? 'certificateChanged' : 'addressChecked');
		});
	}

	function forgetOld() {
		return run('forget', async () => {
			if (!candidate?.changed) return;
			await forgetWorkshop(candidate.address, candidate.code);
			candidate = undefined;
		});
	}

	function switchBase(target?: Candidate, proof?: WorkshopProof) {
		void run('switch', async (record) => {
			const epoch = sessionEpoch();
			const token = getToken();
			if (!(await settleQueues())) throw new Error(t.unsaved);
			if (epoch !== sessionEpoch() || token !== getToken()) return;
			if (target) {
				if (target !== candidate || target.changed) return;
				record('connectRequested');
				if (proof) {
					pin = '';
					pinAttempt++;
					await useWorkshop(target.address, target.code, proof);
				} else await useWorkshop(target.address, target.code);
			} else await leaveWorkshop(forget);
		});
	}
</script>

{#snippet code(value: string)}
	<div class="code">
		<span>{t.code}</span>
		<strong>{value}</strong>
	</div>
{/snippet}

{#if !desktop}
	<Callout tone="info">{t.browser}</Callout>
{:else if connection}
	{#if guided}
		<div class="step" bind:this={step} tabindex="-1">
			{#if stage === 'home'}
				<Card>
					<div class="group">
						<h2>{t.chooseTask}</h2>
						<p>
							{connection.mode === 'host'
								? t.active
								: connection.mode === 'client'
									? t.client
									: t.onlyHere}
						</p>
						{#if connection.mode === 'local' && connection.problem && manage}<Callout tone="warning"
								>{t.networkFailed}</Callout
							>{/if}
						{#if connection.mode === 'host' && connection.phone_problem && manage}<Callout
								tone="warning">{connection.phone_problem}</Callout
							>{/if}
						{#if connection.mode === 'client' && connection.vps_private}<Callout tone="info"
								>{ru.vps.privateClient}</Callout
							>{/if}
						{#if archived}<Callout tone="info">{ru.vps.archived}</Callout>{/if}
						{#if !busy}
							{#if !(connection.mode === 'client' && connection.vps_private)}
								<OptionCard
									title={t.phone}
									description={t.phoneIntro}
									icon={Smartphone}
									onclick={() => selectStage('phone')}
								/>
							{/if}
							{#if connection.mode !== 'client' && !editingVps}
								<OptionCard
									title={t.other}
									description={t.otherHint}
									icon={Monitor}
									onclick={() => selectStage('share')}
								/>
							{/if}
							{#if connection.mode !== 'host' && !archived && !managedVps && !editingVps}
								<OptionCard
									title={t.here}
									description={connection.mode === 'client' ? t.hereActive : t.hereHint}
									icon={Laptop}
									onclick={() => selectStage('join')}
								/>
							{/if}
							{#if vpsOwner && (server || connection.mode !== 'client')}
								<OptionCard
									title={server ? ru.vps.server : t.server}
									description={server ? t.serverManage : t.serverHint}
									icon={Server}
									onclick={() => selectStage('server')}
								/>
							{/if}
						{:else}<p role="status">{ru.common.loading}</p>{/if}
					</div>
				</Card>
			{:else if !transfer && !wizard && !editingVps}
				<Button
					icon={ArrowLeft}
					variant="ghost"
					disabled={!!busy || serverBusy}
					onclick={() => selectStage('home')}>{t.chooseAgain}</Button
				>
			{/if}
		</div>
	{/if}

	{#if vpsOwner && !transfer && stage === 'server'}
		{#if server}
			<Card>
				<VpsServer
					status={server}
					connecting={connection.mode !== 'client'}
					{archived}
					onbusy={(value) => (serverBusy = value)}
					oncancel={closeVps}
				/>
			</Card>
		{:else if wizard}
			<Card><VpsWizard oncancel={closeVps} /></Card>
		{:else}
			<Card>
				<section class="group" aria-label={ru.vps.placement}>
					<h2>{ru.vps.placement}</h2>
					<p>{ru.vps.placementHint}</p>
					<div class="row">
						<Button
							icon={Server}
							variant="primary"
							disabled={!!busy}
							onclick={() => {
								candidate = undefined;
								error = '';
								wizard = true;
							}}>{ru.vps.move}</Button
						>
						{#if connection.mode === 'local'}
							<Button
								disabled={!!busy}
								onclick={() => {
									candidate = undefined;
									error = '';
									transfer = true;
								}}>{t.transfer}</Button
							>
						{/if}
					</div>
				</section>
			</Card>
		{/if}
	{/if}
	{#if connection.mode === 'local' && vpsOwner && transfer}
		<Card>
			<div class="group">
				<h2>{t.transfer}</h2>
				{#if prepared}
					{@const [folder, totals] = prepared}
					<Callout tone="info" title={t.prepared}>{t.deliver}</Callout>
					<strong class="address">{folder}</strong>
					<p>{t.importHint}</p>
					<code class="address">mw-server transfer-from-sqlite "/srv/mywork-transfer"</code>
					<p>{t.compareReport}</p>
					<strong>{t.totals(totals.orders, totals.clients, totals.files)}</strong>
					<Checkbox label={t.verified} bind:checked={verified} />
				{:else}
					<p>{t.transferHint}</p>
				{/if}
				<div class="row">
					{#if prepared}
						<Button variant="primary" disabled={!verified} onclick={proceed}>{t.proceed}</Button>
					{:else}
						<Button variant="primary" disabled={!!busy} busy={busy === 'transfer'} onclick={prepare}
							>{t.prepare}</Button
						>
					{/if}
					<Button disabled={!!busy} onclick={closeTransfer}>{t.cancelTransfer}</Button>
				</div>
			</div>
		</Card>
	{/if}

	{#if stage === 'server' && managedVps && !archived}
		<Card>
			<Disclosure title={t.otherWorkshop} icon={Server} inset>
				{@render connectionForm()}
			</Disclosure>
		</Card>
	{/if}

	{#if !guided || stage === 'share' || (stage === 'phone' && openMode)}
		{#if connection.mode === 'host'}
			<Card>
				<div class="group">
					<h2>{t.active}</h2>
					{#if guided}
						<DesktopInvite host={connection} {manage} />
					{:else}
						{@render code(connection.code)}
						{#each new Set(connection.addresses) as host (host)}
							<strong class="address">{host}</strong>
						{/each}
					{/if}
					{#if manage}
						<div>
							<Button disabled={!!busy} onclick={() => (confirmStop = true)}>{t.stop}</Button>
						</div>
					{/if}
				</div>
			</Card>
		{:else if connection.mode === 'local'}
			{#if manage}
				<Card>
					<div class="group">
						<h2>{stage === 'phone' ? t.phone : t.other}</h2>
						<p>{t.hostHint}</p>
						{#if connection.problem}
							<Callout tone="warning">{connection.problem}</Callout>
							<div><Button disabled={!!busy} onclick={stopHost}>{t.stop}</Button></div>
						{/if}
						{#if openMode}
							<Callout tone="info">{t.first}</Callout>
							<div><Button disabled={!!busy} onclick={createAdmin}>{t.admin}</Button></div>
						{:else}
							<PhoneAccess
								{connection}
								{manage}
								{busy}
								bind:error={phoneError}
								onaction={phoneAction}
							/>
						{/if}
					</div>
				</Card>
			{:else if settings}<Callout tone="info">{t.askAdmin}</Callout>{/if}
		{/if}
	{/if}
	{#if (!guided || stage === 'join') && connection.mode !== 'host'}
		{#if connection.mode === 'client'}
			{#if !managedVps}
				<Card>
					<div class="group">
						<h2>{t.client}</h2>
						<strong class="address">{connection.address}</strong>
						{#if connection.vps_private}
							<p>{ru.vps.privateClient}</p>
						{:else}
							{@render code(connection.code)}
						{/if}
						{#if connection.vps_archived}
							<Callout tone="info">{ru.vps.archived}</Callout>
						{:else}
							<p>{t.localHint}</p>
							<Checkbox label={t.forget} bind:checked={forget} disabled={!!busy} />
							<div><Button disabled={!!busy} onclick={() => switchBase()}>{t.local}</Button></div>
						{/if}
					</div>
				</Card>
			{/if}
		{/if}
		{#if !managedVps && !archived}
			<Card>
				<div class="group">
					<h2>{t.connect}</h2>
					{@render connectionForm()}
				</div>
			</Card>
		{/if}
	{/if}
	{#if stage === 'phone' && !openMode && connection.mode !== 'client'}
		{#if manage || currentPhone}
			<Card>
				<div class="group">
					{#if !goal && !currentPhone}
						<h2>{t.usePhone}</h2>
						<p>{t.firstStep}</p>
						<OptionCard
							icon={Smartphone}
							title={t.loginGoal}
							description={t.loginGoalHint}
							onclick={() => (goal = 'login')}
						/>
						<OptionCard
							icon={Camera}
							title={t.photoGoal}
							description={t.photoGoalHint}
							onclick={() => (goal = 'photo')}
						/>
					{:else}
						{#if !currentPhone}
							<h2>{goal === 'photo' ? t.photoGoal : t.loginGoal}</h2>
							<p>{t.firstStep}</p>
							{#if connection.mode === 'local'}<p>{t.hostHint}</p>{/if}
						{/if}
						<PhoneAccess
							{connection}
							goal={goal ?? 'login'}
							{manage}
							{busy}
							bind:error={phoneError}
							onaction={phoneAction}
						/>
						{#if !currentPhone && goal}
							<div>
								<Button
									variant="ghost"
									disabled={!!busy}
									onclick={() => {
										goal = undefined;
										phoneError = '';
									}}>{t.otherGoal}</Button
								>
							</div>
						{/if}
					{/if}
				</div>
			</Card>
		{:else if connection.mode === 'local'}
			<Callout tone="info">{t.askAdmin}</Callout>
		{/if}
	{/if}
{:else if !error}
	<p role="status">{ru.common.loading}</p>
{/if}
{#if settings && !openMode && showLogin}
	<Card>
		<div class="group">
			<h2>{ru.mobile.title}</h2>
			{#if !desktop && display.phone}
				<p>{plain ? ru.mobile.httpPhone : ru.mobile.install}</p>
			{:else}
				{#if connection?.mode === 'host' && mainAddress && (manage || currentPhone)}
					<Disclosure title={t.otherLogin} icon={QrCode} inset>
						<p>{connection.http?.photos_only ? t.photoOnlyLogin : ru.mobile.httpsLogin}</p>
						{@render loginButton()}
					</Disclosure>
				{:else}
					{#if mainAddress}<p>{ru.mobile.httpsLogin}</p>{/if}
					{#if connection?.mode === 'client'}<Callout tone="info">{t.remotePhone}</Callout>{/if}
					{#if plain}<Callout tone="warning">{ru.mobile.httpWarning}</Callout>{/if}
					{@render loginButton()}
				{/if}
			{/if}
		</div>
	</Card>
	{#if pairing}
		<Dialog bind:open={pairing} size="sm" title={ru.mobile.connect}>
			<MobileTicketPanel target={{ kind: 'login' }} />
			{#snippet footer()}<Button onclick={() => (pairing = false)}>{ru.common.close}</Button
				>{/snippet}
		</Dialog>
	{/if}
{/if}

{#snippet loginButton()}
	<p>{username ? t.account(username) : ru.mobile.intro}</p>
	<div>
		<Button icon={QrCode} disabled={!!busy} onclick={() => (pairing = true)}
			>{ru.mobile.connect}</Button
		>
	</div>
{/snippet}

{#if settings}
	<div>
		<SupportJournal {version} section={stage === 'server' ? 'vps' : 'all'} label={t.help} />
	</div>
{/if}
<ConfirmDialog
	bind:open={confirmStop}
	title={t.stopTitle}
	description={t.stopWarning}
	confirmLabel={t.stop}
	onconfirm={stopHost}
/>
{#snippet connectionForm()}
	<p>{t.connectHint}</p>
	<div>
		<Button icon={Search} busy={busy === 'discover'} disabled={!!busy} onclick={search}
			>{t.discover}</Button
		>
	</div>
	{#if results}
		{#each results as workshop (workshop.address)}
			<OptionCard
				icon={Server}
				title={workshop.name || workshop.address}
				description={workshop.address}
				onclick={() => check(workshop.address)}
			/>
		{:else}
			<p>{t.empty}</p>
		{/each}
	{/if}
	<TextInput
		label={t.address}
		bind:ref={addressInput}
		placeholder="192.168.1.10:8443"
		bind:value={address}
		disabled={!!busy}
		oninput={() => {
			clearCandidate();
			error = '';
		}}
		onenter={() => check(address)}
	/>
	{#if candidate?.changed}
		<Callout tone="danger" title={t.changed}>{t.blocked}</Callout>
		<div>
			<Button disabled={!!busy} onclick={() => (confirmForget = true)}>{t.forgetOld}</Button>
		</div>
		<ConfirmDialog
			bind:open={confirmForget}
			title={t.forgetTitle}
			description={t.forgetWarning(candidate.address, candidate.code)}
			confirmLabel={t.forgetConfirm}
			onconfirm={forgetOld}
		/>
	{:else if candidate}
		{#if !candidate.known && !manual}
			<p>{t.getCode}</p>
			{#key pinAttempt}
				<PairingCode
					label={t.transferCode}
					bind:value={pin}
					disabled={!!busy}
					onenter={() => {
						if (pin) switchBase(candidate, { pin });
					}}
				/>
			{/key}
			<div class="row">
				<Button
					disabled={!pin || !!busy}
					busy={busy === 'switch'}
					variant="primary"
					onclick={() => switchBase(candidate, { pin })}>{t.restart}</Button
				>
				<Button
					disabled={!!busy}
					variant="ghost"
					onclick={() => {
						pin = '';
						error = '';
						manual = true;
					}}>{t.legacy}</Button
				>
			</div>
		{:else}
			{@render code(candidate.code)}
			<p>{candidate.known ? t.known : t.compare}</p>
			<div class="row">
				<Button
					disabled={!!busy}
					busy={busy === 'switch'}
					variant="primary"
					onclick={() => switchBase(candidate, candidate?.known ? undefined : { manual: true })}
				>
					{candidate.known ? t.restart : t.confirm}
				</Button>
				{#if !candidate.known && !candidate.vps}<Button
						disabled={!!busy}
						onclick={() => (manual = false)}>{t.shortCode}</Button
					>{/if}
			</div>
		{/if}
	{:else}
		<div>
			<Button
				disabled={!!busy || !address.trim()}
				busy={busy === 'check'}
				onclick={() => check(address)}>{t.check}</Button
			>
		</div>
	{/if}
{/snippet}
{#if error}
	<Callout tone="danger">{error}</Callout>
{/if}
{#if adding}
	<UserAddDialog
		administrator
		bind:open={adding}
		{roles}
		oncreated={() => {
			queueLoginNotice({ message: t.adminCreated, tone: 'success' });
			signInAgain();
		}}
	/>
{/if}

<style>
	.step:focus {
		outline: none;
	}
	.group {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: var(--space-3);
	}
	h2,
	p {
		margin: 0;
	}
	h2 {
		font-size: var(--text-lg);
		font-weight: 600;
	}
	p,
	.code span {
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
