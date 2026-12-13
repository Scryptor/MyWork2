<!-- Один выбор рабочего места до входа и в настройках. Хостом управляет только вошедший администратор. -->
<script lang="ts">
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
	import { settleQueues } from '#lib/app/session-reset.js';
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
		type Workshop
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
		onstatus
	}: {
		manage?: boolean;
		openMode?: boolean;
		settings?: boolean;
		onstatus?: (status: NetworkStatus) => void;
	} = $props();

	const t = ru.network;
	const desktop = isTauri();
	const plain = !desktop && plainNetwork();
	let connection = $state.raw<NetworkStatus>();
	const phoneLogin = $derived(
		connection?.mode === 'host' &&
			(connection.phone ?? (connection.http?.photos_only ? null : connection.http))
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
		await tick();
		addressInput?.focus();
	}

	function closeTransfer() {
		prepared = null;
		verified = false;
		transfer = false;
		error = '';
	}

	async function run(action: string, operation: () => Promise<void>) {
		if (busy) return;
		busy = action;
		error = '';
		phoneError = '';
		try {
			await operation();
		} catch (e) {
			const message = e instanceof Error ? e.message : ru.platform.failed;
			if (action === 'phone') phoneError = message;
			else error = message;
		} finally {
			busy = '';
		}
	}

	onMount(() => {
		if (desktop)
			void run('load', async () => {
				connection = await status();
				onstatus?.(connection);
				if (vpsOwner && getToken()) {
					try {
						server = await vps().status();
					} catch (reason) {
						error = vpsError(reason);
					}
				}
			});
	});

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
		void run('host', async () => {
			connection = await setHost(null);
			candidate = undefined;
		});
	}

	function phoneAction(operation: () => Promise<NetworkStatus | void>) {
		void run('phone', async () => {
			const updated = await operation();
			if (updated) {
				connection = updated;
				candidate = undefined;
			}
		});
	}

	function search() {
		void run('discover', async () => {
			results = undefined;
			candidate = undefined;
			results = await findWorkshops();
		});
	}

	function check(value: string) {
		void run('check', async () => {
			candidate = undefined;
			address = value;
			candidate = await inspectWorkshop(value);
			address = candidate.address;
		});
	}

	function forgetOld() {
		return run('forget', async () => {
			if (!candidate?.changed) return;
			await forgetWorkshop(candidate.address, candidate.code);
			candidate = undefined;
		});
	}

	function switchBase(target?: Candidate) {
		void run('switch', async () => {
			if (!(await settleQueues())) throw new Error(t.unsaved);
			if (target) {
				candidate = undefined;
				await useWorkshop(target.address, target.code);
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

{#if desktop && connection && vpsOwner && !transfer && (server || connection.mode !== 'client')}
	{#if server}
		<Card>
			<VpsServer
				status={server}
				connecting={connection.mode !== 'client'}
				{archived}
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

{#if !desktop}
	<Callout tone="info">{t.browser}</Callout>
{:else if connection && !editingVps}
	{#if connection.mode === 'host'}
		<Card>
			<div class="group">
				<h2>{t.active}</h2>
				<p>{t.activeHint}</p>
				{@render code(connection.code)}
				{#if connection.addresses.length}
					<p>{t.addresses}</p>
					{#each [...new Set(connection.addresses)] as host (host)}
						<strong class="address">{host}</strong>
					{/each}
				{:else}
					<Callout tone="warning">{t.noAddress}</Callout>
				{/if}
				{#if !connection.discoverable}
					<Callout tone="warning">{t.noDiscovery}</Callout>
				{/if}
				{#if manage}
					<div>
						<Button busy={busy === 'host'} disabled={!!busy} onclick={stopHost}>{t.stop}</Button>
					</div>
				{:else}
					<p>{t.permissions}</p>
				{/if}
			</div>
		</Card>
		{#if settings && !openMode && (manage || connection.http || connection.phone)}
			<Card>
				<PhoneAccess {connection} {manage} {busy} bind:error={phoneError} onaction={phoneAction} />
			</Card>
		{/if}
	{:else}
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
		{:else if manage && !transfer}
			<Card>
				<div class="group">
					<h2>{t.host}</h2>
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
		{:else if settings && !manage}
			<p>{t.permissions}</p>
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
							<Button
								variant="primary"
								disabled={!!busy}
								busy={busy === 'transfer'}
								onclick={prepare}>{t.prepare}</Button
							>
						{/if}
						<Button disabled={!!busy} onclick={closeTransfer}>{t.cancelTransfer}</Button>
					</div>
				</div>
			</Card>
		{/if}
		{#if !transfer && !managedVps && !archived}
			<Card>
				<div class="group">
					<h2>{t.connect}</h2>
					{@render connectionForm()}
				</div>
			</Card>
		{/if}
	{/if}
{/if}
{#if settings && !openMode && !transfer && !editingVps && (!desktop || connection?.mode === 'host' || (connection?.mode === 'client' && !connection.vps_private))}
	<Card>
		<div class="group">
			<h2>{ru.mobile.title}</h2>
			{#if !desktop && display.phone}
				<p>{plain ? ru.mobile.httpPhone : ru.mobile.install}</p>
			{:else}
				<p>{ru.mobile.intro}</p>
				{#if plain}
					<Callout tone="warning">{ru.mobile.httpWarning}</Callout>
				{:else if connection?.mode === 'host' && (!phoneLogin || !lanIps(connection.addresses).includes(phoneLogin.ip))}
					<p>{ru.mobile.httpsLogin}</p>
				{/if}
				<div>
					<Button icon={QrCode} disabled={!!busy} onclick={() => (pairing = true)}
						>{ru.mobile.connect}</Button
					>
				</div>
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
{#if managedVps && !archived}
	<Card>
		<Disclosure title={t.otherWorkshop} icon={Server} inset>
			{@render connectionForm()}
		</Disclosure>
	</Card>
{/if}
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
			candidate = undefined;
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
		{@render code(candidate.code)}
		<Callout tone="info">{candidate.known ? t.known : t.compare}</Callout>
		<div>
			<Button variant="primary" disabled={!!busy} onclick={() => switchBase(candidate)}
				>{candidate.known ? t.restart : t.confirm}</Button
			>
		</div>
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
