<!-- Один выбор рабочего места до входа и в настройках. Хостом управляет только вошедший администратор. -->
<script lang="ts">
	import QrCode from '@lucide/svelte/icons/qr-code';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MobileTicketPanel from '#lib/mobile/MobileTicketPanel.svelte';
	import { display } from '#lib/design/prefs.svelte.js';
	import Search from '@lucide/svelte/icons/search';
	import Server from '@lucide/svelte/icons/server';
	import { onMount, tick } from 'svelte';
	import type { TransferReport } from '$api/TransferReport';
	import type { Role } from '$api/Role';
	import { signInAgain } from '#lib/api/client.js';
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
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import OptionCard from '#lib/ui/OptionCard.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import UserAddDialog from './UserAddDialog.svelte';

	let {
		manage = false,
		openMode = false,
		settings = false
	}: {
		manage?: boolean;
		openMode?: boolean;
		settings?: boolean;
	} = $props();

	const t = ru.network;
	const desktop = isTauri();
	let connection = $state.raw<NetworkStatus>();
	let port = $state('8443');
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
		try {
			await operation();
		} catch (e) {
			error = e instanceof Error ? e.message : ru.platform.failed;
		} finally {
			busy = '';
		}
	}

	onMount(() => {
		if (desktop)
			void run('load', async () => {
				connection = await status();
			});
	});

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

	function configure(enable: boolean) {
		void run('host', async () => {
			if (enable && (!/^\d{1,5}$/.test(port) || Number(port) < 1 || Number(port) > 65535)) {
				throw new Error(t.badPort);
			}
			connection = await setHost(enable ? Number(port) : null);
			candidate = undefined;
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

{#if !desktop}
	<Callout tone="info">{t.browser}</Callout>
{:else if connection}
	{#if connection.mode === 'host'}
		<Card>
			<div class="group">
				<h2>{t.active}</h2>
				<p>{t.activeHint}</p>
				{@render code(connection.code)}
				{#if connection.addresses.length}
					<p>{t.addresses}</p>
					{#each connection.addresses as host (host)}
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
						<Button busy={busy === 'host'} onclick={() => configure(false)}>{t.stop}</Button>
					</div>
				{:else}
					<p>{t.permissions}</p>
				{/if}
			</div>
		</Card>
	{:else}
		{#if connection.mode === 'client'}
			<Card>
				<div class="group">
					<h2>{t.client}</h2>
					<strong class="address">{connection.address}</strong>
					{@render code(connection.code)}
					<p>{t.localHint}</p>
					<Checkbox label={t.forget} bind:checked={forget} disabled={!!busy} />
					<div><Button disabled={!!busy} onclick={() => switchBase()}>{t.local}</Button></div>
				</div>
			</Card>
		{:else if manage && !transfer}
			<Card>
				<div class="group">
					<h2>{t.host}</h2>
					<p>{t.hostHint}</p>
					{#if connection.problem}
						<Callout tone="warning">{connection.problem}</Callout>
						<div><Button disabled={!!busy} onclick={() => configure(false)}>{t.stop}</Button></div>
					{/if}
					{#if openMode}
						<Callout tone="info">{t.first}</Callout>
						<div><Button disabled={!!busy} onclick={createAdmin}>{t.admin}</Button></div>
					{:else}
						<div class="row">
							<TextInput
								label={t.port}
								inputmode="numeric"
								maxlength={5}
								bind:value={port}
								disabled={!!busy}
							/>
							<Button
								variant="primary"
								icon={Server}
								busy={busy === 'host'}
								disabled={!!busy}
								onclick={() => configure(true)}>{t.start}</Button
							>
						</div>
					{/if}
				</div>
			</Card>
		{:else if settings && !manage}
			<p>{t.permissions}</p>
		{/if}
		{#if connection.mode === 'local' && settings && manage && !openMode}
			{#if transfer}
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
								<Button variant="primary" disabled={!verified} onclick={proceed}>{t.proceed}</Button
								>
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
			{:else}
				<div>
					<Button
						disabled={!!busy}
						onclick={() => {
							candidate = undefined;
							transfer = true;
						}}>{t.transfer}</Button
					>
				</div>
			{/if}
		{/if}
		{#if !transfer}
			<Card>
				<div class="group">
					<h2>{t.connect}</h2>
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
							<Button disabled={!!busy} onclick={() => (confirmForget = true)}>{t.forgetOld}</Button
							>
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
				</div>
			</Card>
		{/if}
	{/if}
{/if}
{#if settings && !openMode && !transfer && (!desktop || connection?.mode === 'host' || connection?.mode === 'client')}
	<Card>
		<div class="group">
			<h2>{ru.mobile.title}</h2>
			{#if !desktop && display.phone}
				<p>{ru.mobile.install}</p>
			{:else}
				<p>{ru.mobile.intro}</p>
				<div>
					<Button icon={QrCode} onclick={() => (pairing = true)}>{ru.mobile.connect}</Button>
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
