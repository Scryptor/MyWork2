<!-- Один выбор рабочего места до входа и в настройках. Хостом управляет только вошедший администратор. -->
<script lang="ts">
	import Smartphone from '@lucide/svelte/icons/smartphone';
	import Camera from '@lucide/svelte/icons/camera';
	import Laptop from '@lucide/svelte/icons/laptop';
	import Monitor from '@lucide/svelte/icons/monitor';
	import Activity from '@lucide/svelte/icons/activity';
	import DiagnosticNetwork from './DiagnosticNetwork.svelte';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import DesktopInvite from './DesktopInvite.svelte';
	import JoinWorkshop from './JoinWorkshop.svelte';
	import WizardStep from '#lib/ui/WizardStep.svelte';
	import Folder from '@lucide/svelte/icons/folder';
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import {
		beginSupport,
		recordSupport,
		currentSupport,
		onSupportReset
	} from '#lib/support/journal.js';
	import QrCode from '@lucide/svelte/icons/qr-code';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import MobileTicketPanel from '#lib/mobile/MobileTicketPanel.svelte';
	import { configuredOrigin } from '#lib/mobile/address.js';
	import { plainNetwork } from '#lib/mobile/transport.js';
	import { display } from '#lib/design/prefs.svelte.js';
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
		prepareTransfer,
		leaveWorkshop,
		setHost,
		status,
		type NetworkStatus
	} from '#lib/platform/network.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import { reopenVps, vps, type VpsStatus } from '#lib/platform/vps.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import OptionCard from '#lib/ui/OptionCard.svelte';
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
	type Stage = 'home' | 'share' | 'phone' | 'join' | 'server' | 'diagnostics';
	let stage = $state<Stage>('home');
	let goal = $state<'login' | 'photo'>();
	let clientAction = $state<'connect' | 'leave'>();
	let direct = $state(false);
	let compare = $state(false);
	let confirmStop = $state(false);
	let confirmReplace = $state(false);
	let step = $state<HTMLDivElement>();
	let connection = $state.raw<NetworkStatus>();
	const savedVps = $derived(connection?.mode === 'local' ? connection.saved_vps : undefined);
	const guided = $derived(settings && desktop);
	const currentPhone = $derived(
		connection?.mode === 'host' && (connection.phone || connection.http || connection.phone_problem)
	);

	function selectStage(next: Stage) {
		if (busy || serverBusy) return;
		const reload = stage === 'server' && next === 'home';
		stage = next;
		error = phoneError = '';
		direct = false;
		clientAction = undefined;
		forget = false;
		goal = undefined;
		if (next === 'server') recordSupport('vpsOpen');
		if (reload) loadStatus();
		void tick().then(() => step?.focus());
	}
	const plain = !desktop && plainNetwork();
	const showLogin = $derived(
		!desktop ||
			(stage === 'phone' &&
				(connection?.mode === 'client'
					? !connection.vps_private
					: connection?.mode === 'host' && !currentPhone && !manage))
	);
	let phoneError = $state('');
	let forget = $state(false);
	let error = $state('');
	let busy = $state('');
	let roles = $state.raw<Role[]>([]);
	let adding = $state(false);
	let transfer = $state(false);
	let wizard = $state(false);
	let server = $state.raw<VpsStatus | null>(null);
	let serverBusy = $state(false);
	let returning = $state(false);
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

	function proceed() {
		if (!prepared || !verified) return;
		closeTransfer();
		direct = true;
		stage = 'join';
	}

	function closeTransfer() {
		prepared = null;
		compare = false;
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
			record(action === 'phone' && stage === 'phone' ? 'phoneError' : 'networkError', undefined, e);
			if (action === 'phone') phoneError = message;
			else error = message;
		} finally {
			busy = '';
		}
	}

	function loadStatus() {
		if (desktop)
			void run('load', async (record) => {
				const active = currentSupport();
				const result = await status();
				if (!active()) return;
				connection = result;
				record('networkOpen');
				onstatus?.(connection);
				if (vpsOwner && getToken()) {
					try {
						const view = await vps().status();
						if (!active() || !vpsOwner) return;
						server = view;
						if (server && (connection.mode !== 'client' || server.stage !== 'ready'))
							stage = 'server';
					} catch (reason) {
						if (!active()) return;
						server = null;
						error = vpsError(reason);
					}
				}
			});
	}
	onMount(() => {
		loadStatus();
		return onSupportReset(() => {
			if (stage === 'diagnostics') {
				stage = 'home';
				connection = undefined;
			} else if (server || wizard || stage === 'server') {
				closeVps();
				stage = 'home';
				connection = undefined;
				error = returning ? '' : ru.vps.errors.denied;
			}
		});
	});

	function closeVps() {
		confirmReplace = false;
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
			}
		});
	}

	function switchWorkshop(action: 'reopen' | 'leave') {
		void run(action, async () => {
			const epoch = sessionEpoch();
			const token = getToken();
			if (!(await settleQueues())) throw new Error(t.unsaved);
			if (epoch !== sessionEpoch() || token !== getToken()) return;
			if (action === 'reopen') {
				try {
					await reopenVps();
				} catch (reason) {
					throw new Error(vpsError(reason), { cause: reason });
				}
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
	{#if savedVps && stage === 'home' && !busy}
		<OptionCard
			title={ru.vps.reopen}
			description={ru.vps.reopenHint(savedVps)}
			icon={Server}
			onclick={() => switchWorkshop('reopen')}
		/>
	{/if}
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
							{#if manage && !openMode && connection.mode === 'host'}
								<OptionCard
									title={t.pc.title}
									description={t.pc.intro}
									icon={Activity}
									onclick={() => selectStage('diagnostics')}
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

	{#if guided && manage && !openMode && connection.mode === 'host' && stage === 'diagnostics'}
		<Card><DiagnosticNetwork onbusy={(value) => (serverBusy = value)} /></Card>
	{/if}

	{#if vpsOwner && !transfer && stage === 'server'}
		{#if server}
			<Card>
				<VpsServer
					status={server}
					connecting={connection.mode !== 'client'}
					{archived}
					onbusy={(value) => (serverBusy = value)}
					onreturn={() => (returning = true)}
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
					<OptionCard
						icon={Server}
						title={ru.vps.move}
						description={t.moveHelp}
						onclick={() => {
							if (!busy) {
								error = '';
								if (savedVps) confirmReplace = true;
								else wizard = true;
							}
						}}
					/>
					{#if connection.mode === 'local'}
						<OptionCard
							icon={Folder}
							title={t.transfer}
							description={t.transferHelp}
							onclick={() => {
								if (!busy) {
									error = '';
									transfer = true;
								}
							}}
						/>
					{/if}
				</section>
			</Card>
		{/if}
	{/if}
	{#if connection.mode === 'local' && vpsOwner && transfer}
		<Card>
			<WizardStep
				step={prepared ? (compare ? 3 : 2) : 1}
				total={3}
				title={prepared ? (compare ? t.checkCopy : t.deliverCopy) : t.makeCopy}
				hint={prepared ? (compare ? t.compareReport : t.deliver) : t.transferHint}
				busy={!!busy}
				onback={compare
					? () => {
							compare = false;
							verified = false;
						}
					: undefined}
			>
				{#if prepared}
					{@const [folder, totals] = prepared}
					{#if compare}
						<strong>{t.totals(totals.orders, totals.clients, totals.files)}</strong>
						<Checkbox label={t.verified} bind:checked={verified} />
					{:else}
						<strong class="address">{folder}</strong>
						<Disclosure title={t.importHelp} icon={Server} inset>
							<p>{t.importHint}</p>
							<code class="address">mw-server transfer-from-sqlite "/srv/mywork-transfer"</code>
						</Disclosure>
					{/if}
				{/if}
				{#snippet actions()}
					{#if !prepared}
						<Button variant="primary" disabled={!!busy} busy={busy === 'transfer'} onclick={prepare}
							>{t.prepare}</Button
						>
					{:else if !compare}
						<Button variant="primary" onclick={() => (compare = true)}>{ru.common.next}</Button>
					{:else}
						<Button variant="primary" disabled={!verified} onclick={proceed}>{t.proceed}</Button>
					{/if}
					<Button disabled={!!busy} variant="ghost" onclick={closeTransfer}
						>{t.cancelTransfer}</Button
					>
				{/snippet}
			</WizardStep>
		</Card>
	{/if}

	{#if stage === 'server' && managedVps && !archived}
		<Card>
			<Disclosure title={t.otherWorkshop} icon={Server} inset>
				<JoinWorkshop bind:busy bind:error {direct} />
			</Disclosure>
		</Card>
	{/if}

	{#if !guided || stage === 'share' || (stage === 'phone' && openMode)}
		{#if connection.mode === 'host'}
			<Card>
				<div class="group">
					{#if guided}
						<DesktopInvite
							host={connection}
							onrefresh={loadStatus}
							{manage}
							disabled={!!busy}
							onfinish={() => selectStage('home')}
							onstop={() => (confirmStop = true)}
						/>
					{:else}
						<h2>{t.active}</h2>
						{@render code(connection.code)}
						{#each new Set(connection.addresses) as host (host)}
							<strong class="address">{host}</strong>
						{/each}
						{#if manage}<div>
								<Button disabled={!!busy} onclick={() => (confirmStop = true)}>{t.stop}</Button>
							</div>{/if}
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
	{#if (!guided || stage === 'join') && connection.mode !== 'host' && !managedVps}
		<Card>
			{#if connection.mode === 'client' && clientAction !== 'connect'}
				{#if clientAction === 'leave'}
					<WizardStep
						step={2}
						total={2}
						title={t.local}
						hint={t.localHint}
						busy={!!busy}
						onback={() => {
							clientAction = undefined;
							forget = false;
							error = '';
						}}
					>
						{#if connection.vps_private}<p>{ru.vps.privateLeave}</p>{/if}
						<Checkbox label={t.forget} bind:checked={forget} disabled={!!busy} />
						{#snippet actions()}<Button
								variant="primary"
								disabled={!!busy}
								onclick={() => switchWorkshop('leave')}>{t.local}</Button
							>{/snippet}
					</WizardStep>
				{:else}
					<div class="group">
						<h2>{t.client}</h2>
						<strong class="address">{connection.address}</strong>
						{#if connection.vps_private}<p>{ru.vps.privateClient}</p>
						{:else}<Disclosure inset title={t.code} icon={Server}
								><strong class="address">{connection.code}</strong></Disclosure
							>{/if}
						{#if archived}<Callout tone="info">{ru.vps.archived}</Callout>
						{:else}
							<OptionCard
								icon={Server}
								title={t.otherWorkshop}
								description={t.hereHint}
								onclick={() => (clientAction = 'connect')}
							/>
							<OptionCard
								icon={Laptop}
								title={t.local}
								description={t.localHint}
								onclick={() => (clientAction = 'leave')}
							/>
						{/if}
					</div>
				{/if}
			{:else if !archived}
				<JoinWorkshop
					bind:busy
					bind:error
					{direct}
					onback={connection.mode === 'client'
						? () => {
								clientAction = undefined;
								error = '';
							}
						: undefined}
				/>
			{/if}
		</Card>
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
						<PhoneAccess
							{connection}
							goal={goal ?? 'login'}
							{manage}
							{busy}
							{username}
							bind:error={phoneError}
							onaction={phoneAction}
							onback={() => {
								goal = undefined;
								phoneError = '';
							}}
							onfinish={() => selectStage('home')}
							onlogin={() => (pairing = true)}
							onrefresh={loadStatus}
						/>
					{/if}
					{#if connection.mode === 'host' && (!goal || currentPhone) && !configuredOrigin(connection, 'login')}
						<Disclosure title={t.otherLogin} icon={QrCode} inset>
							<p>{connection.http?.photos_only ? t.photoOnlyLogin : ru.mobile.httpsLogin}</p>
							{@render loginButton()}
						</Disclosure>
					{/if}
				</div>
			</Card>
		{:else if connection.mode === 'local'}
			<Callout tone="info">{t.askAdmin}</Callout>
		{/if}
	{/if}
{:else if !error}
	<p role="status">{returning ? ru.vps.returnStarted : ru.common.loading}</p>
{/if}
{#if settings && !openMode && showLogin}
	<Card>
		<div class="group">
			<h2>{ru.mobile.title}</h2>
			{#if !desktop && display.phone}
				<p>{plain ? ru.mobile.httpPhone : ru.mobile.install}</p>
			{:else}
				{#if connection?.mode === 'host'}<p>{ru.mobile.httpsLogin}</p>{/if}
				{#if connection?.mode === 'client'}<Callout tone="info">{t.remotePhone}</Callout>{/if}
				{#if plain}<Callout tone="warning">{ru.mobile.httpWarning}</Callout>{/if}
				{@render loginButton()}
			{/if}
		</div>
	</Card>
{/if}
{#if settings && !openMode && pairing}
	<Dialog bind:open={pairing} size="sm" title={ru.mobile.connect}>
		<MobileTicketPanel target={{ kind: 'login' }} />
		{#snippet footer()}<Button onclick={() => (pairing = false)}>{ru.common.close}</Button
			>{/snippet}
	</Dialog>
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
{#if savedVps && stage === 'server' && vpsOwner}
	<ConfirmDialog
		bind:open={confirmReplace}
		title={ru.vps.replaceTitle}
		description={ru.vps.replaceHint(savedVps)}
		confirmLabel={ru.vps.proceed}
		onconfirm={() => {
			wizard = true;
		}}
	/>
{/if}
<ConfirmDialog
	bind:open={confirmStop}
	title={t.stopTitle}
	description={t.stopWarning}
	confirmLabel={t.stop}
	onconfirm={stopHost}
/>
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
