<!-- Одинаковые настройки при запуске хоста и при включении порта телефона отдельно. -->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import { getToken } from '#lib/api/session.js';
	import { sessionEpoch } from '#lib/app/session-reset.js';
	import { beginSupport } from '#lib/support/journal.js';
	import Settings2 from '@lucide/svelte/icons/settings-2';
	import Server from '@lucide/svelte/icons/server';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { ru } from '#lib/i18n/ru.js';
	import { lanIps } from '#lib/mobile/address.js';
	import {
		exportPhoneCa,
		checkNetworkPorts,
		type AvailablePorts,
		pickPhonePem,
		setHost,
		setLanHttp,
		setPhoneHttps,
		type NetworkStatus,
		type PhoneHttps
	} from '#lib/platform/network.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Wifi from '@lucide/svelte/icons/wifi';
	import { phoneAccess as p } from '#lib/i18n/phone-access.js';
	import NetworkAddress from './NetworkAddress.svelte';
	import PhoneReady from './PhoneReady.svelte';
	import OptionCard from '#lib/ui/OptionCard.svelte';
	import WizardStep from '#lib/ui/WizardStep.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	let {
		connection,
		goal = 'computers',
		manage,
		busy,
		error = $bindable(''),
		username,
		onlogin,
		onback,
		onfinish,
		onrefresh,
		onaction
	}: {
		connection: Exclude<NetworkStatus, { mode: 'client' }>;
		goal?: 'computers' | 'login' | 'photo';
		manage: boolean;
		busy: string;
		error: string;
		username?: string;
		onlogin?: () => void;
		onback?: () => void;
		onfinish?: () => void;
		onrefresh?: () => void;
		onaction: (operation: () => Promise<NetworkStatus | void>) => void;
	} = $props();

	const t = ru.network;
	const host = $derived(connection.mode === 'host' ? connection : null);
	const endpoint = $derived(host?.phone ?? host?.http);
	const problem = $derived(host?.phone_problem);
	const ips = $derived(lanIps(connection.addresses ?? []));
	type Page = 'method' | 'ip' | 'review';
	let page = $derived<Page>(goal === 'computers' ? 'review' : goal === 'photo' ? 'ip' : 'method');
	let mode = $derived<'http' | 'custom' | 'create' | 'off'>(goal === 'photo' ? 'http' : 'off');
	let started = $state(false);
	const step = $derived(page === 'review' ? 2 : 1);
	const total = $derived(mode === 'create' ? 5 : 3);
	const title = $derived(
		page === 'method'
			? p.method
			: page === 'ip'
				? p.address
				: goal === 'photo'
					? p.photoReview
					: p.review
	);
	let details = $state(false);
	let suggestion = $state.raw<AvailablePorts>();
	let checking = $state(false);
	let active = true;
	onDestroy(() => {
		active = false;
	});
	function resetSuggestion() {
		error = '';
		suggestion = undefined;
	}
	let ip = $derived<string | null>(ips.length === 1 ? ips[0]! : null);
	let hostPort = $state('8443');
	let phonePort = $derived(mode === 'http' ? '80' : '9443');
	let allowLogin = $state(false);
	let chain = $state('');
	let keyFile = $state('');
	let hostname = $state('');
	let exported = $state<string | null>(null);
	const incomplete = $derived(
		mode !== 'off' &&
			(!ip ||
				(mode === 'custom' && (!chain || !keyFile)) ||
				(mode === 'http' && goal === 'login' && !allowLogin))
	);

	function move(next: Page) {
		if (busy) return;
		page = next;
		resetSuggestion();
		allowLogin = false;
		details = false;
	}
	function choose(value: 'http' | 'create' | 'custom') {
		if (busy) return;
		mode = value;
		phonePort = value === 'http' ? '80' : '9443';
		chain = keyFile = hostname = '';
		move('ip');
	}
	function back() {
		if (page === 'review') move('ip');
		else if (page === 'ip' && goal === 'login') move('method');
		else onback?.();
	}
	function parsePort(value: string) {
		if (!/^\d{1,5}$/.test(value) || Number(value) < 1 || Number(value) > 65535)
			throw new Error(t.badPort);
		return Number(value);
	}

	function configure() {
		if (incomplete || busy || page !== 'review') return;
		onaction(async () => {
			const epoch = sessionEpoch();
			const token = getToken();
			const record = beginSupport();
			resetSuggestion();
			const port = host?.port ?? parsePort(hostPort);
			const value = mode === 'off' ? null : parsePort(phonePort);
			if (value !== null && (!ip || !ips.includes(ip))) throw new Error(t.phoneNoAddress);
			if (value === port) throw new Error(t.phonePortBusy);
			checking = true;
			let ports: AvailablePorts;
			try {
				ports = await checkNetworkPorts({
					host: port,
					phone: value !== null && ip ? { ip, port: value, secure: mode !== 'http' } : null
				});
			} catch (e) {
				details = true;
				throw e;
			} finally {
				checking = false;
			}
			if (!active || epoch !== sessionEpoch() || token !== getToken()) return;
			if (ports.host !== port || ports.phone !== value) {
				record('portsSuggested', undefined, ports);
				suggestion = ports;
				return;
			}
			record('portsReady', undefined, ports);
			if (value === null) return setHost(port);
			if (!ip) throw new Error(t.phoneNoAddress);
			started = true;
			if (mode === 'http') {
				const http = { ip, port: value, photos_only: !allowLogin };
				return host ? setLanHttp(http) : setHost(port, { http });
			}
			const phone: PhoneHttps = { ip, port: value };
			if (mode === 'custom') phone.custom = { hostname: hostname.trim(), chain, key: keyFile };
			return host ? setPhoneHttps(phone) : setHost(port, { phone });
		});
	}

	function acceptPorts() {
		if (!suggestion) return;
		hostPort = String(suggestion.host);
		if (suggestion.phone !== null) phonePort = String(suggestion.phone);
		configure();
	}

	function stop() {
		onaction(async () => {
			const next = await (host?.http ? setLanHttp(null) : setPhoneHttps(null));
			started = false;
			exported = null;
			allowLogin = false;
			chain = keyFile = hostname = '';
			return next;
		});
	}
	function pick(kind: 'chain' | 'key') {
		onaction(async () => {
			const file = await pickPhonePem(kind);
			if (!file) return;
			if (kind === 'chain') chain = file;
			else keyFile = file;
		});
	}
	function save() {
		onaction(async () => {
			exported = null;
			exported = await exportPhoneCa();
		});
	}
</script>

<div class="group" role="group" aria-label={goal === 'computers' ? t.host : t.phoneTitle}>
	{#if endpoint}
		{#if !ips.includes(endpoint.ip)}
			<Callout tone="warning">{host?.http ? t.httpLost : t.phoneLost}</Callout>
			<div class="row">
				<Button disabled={!!busy} onclick={onrefresh}>{p.refresh}</Button>
				{#if manage}<Button disabled={!!busy} onclick={stop}
						>{host?.http ? t.httpStop : t.phoneStop}</Button
					>{/if}
			</div>
		{:else}
			<PhoneReady
				{endpoint}
				{manage}
				busy={!!busy}
				{started}
				{username}
				{exported}
				onsave={save}
				onstop={stop}
				{onlogin}
				{onfinish}
			/>
		{/if}
	{:else if suggestion}
		<WizardStep
			step={2}
			{total}
			progress={goal !== 'computers'}
			title={p.replace}
			hint={p.suggestion}
			busy={!!busy}
			onback={resetSuggestion}
		>
			<Callout tone="warning">
				{#if !host && suggestion.host !== Number(hostPort)}<p>
						{t.portSuggestion(t.host, Number(hostPort), suggestion.host)}
					</p>{/if}
				{#if suggestion.phone !== null && suggestion.phone !== Number(phonePort)}<p>
						{t.portSuggestion(t.phone, Number(phonePort), suggestion.phone)}
					</p>{/if}
			</Callout>

			{#if mode === 'http'}<p>{goal === 'login' ? p.unencryptedLogin : p.unencryptedPhotos}</p>{/if}
			{#snippet actions()}{@render controls()}{/snippet}
		</WizardStep>
	{:else if goal === 'computers'}
		{@render settings()}
		<div>{@render controls()}</div>
	{:else if manage}
		<WizardStep
			{step}
			progress={page !== 'method'}
			{total}
			{title}
			hint={page === 'method' ? (problem ? p.failed : p.explain) : undefined}
			onback={page === 'method' && problem ? undefined : back}
			busy={!!busy}
		>
			{#if page === 'method'}
				{#if problem}
					<Callout tone="warning">{problem}</Callout>
					<div><Button disabled={!!busy} onclick={stop}>{t.phoneStop}</Button></div>
				{:else}
					<OptionCard
						icon={Wifi}
						title={p.quick}
						description={p.quickHint}
						onclick={() => choose('http')}
					/>
				{/if}
				<OptionCard
					icon={ShieldCheck}
					title={p.secure}
					description={p.secureHint}
					onclick={() => choose('create')}
				/>
				<Disclosure icon={Settings2} title={p.own} inset>
					<p>{p.ownHint}</p>
					<div>
						<Button onclick={() => choose('custom')} disabled={!!busy}>{t.phoneOwn}</Button>
					</div>
				</Disclosure>
			{:else if page === 'ip'}
				<NetworkAddress
					options={ips.map((value) => ({ value, label: value }))}
					device="phone"
					bind:value={ip}
					disabled={!!busy}
				/>
			{:else}
				<p>{p.ip} <strong class="address">{ip}</strong></p>
				<p>
					{goal === 'photo'
						? p.photos
						: mode === 'http'
							? p.http
							: mode === 'custom'
								? t.phoneCustom
								: p.https}
				</p>
				{#if !host}<p>{p.host}</p>{/if}
				{@render settings()}
			{/if}
			{#snippet actions()}
				{#if page === 'ip'}
					{#if ips.length}<Button
							variant="primary"
							disabled={!ip || !!busy}
							onclick={() => move('review')}>{ru.common.next}</Button
						>{/if}
					<Button variant={ips.length ? 'ghost' : 'primary'} disabled={!!busy} onclick={onrefresh}
						>{p.refresh}</Button
					>
				{:else if page === 'review'}
					{@render controls()}
				{/if}
			{/snippet}
		</WizardStep>
	{:else if problem}
		<Callout tone="warning">{problem}</Callout>
		<p>{t.askAdmin}</p>
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
</div>
{#snippet settings()}
	<p>{p.automatic}</p>
	<Disclosure title={t.details} icon={Settings2} inset bind:expanded={details}>
		<p>{p.ports}</p>
		<div class="row">
			{#if !host}
				<TextInput
					label={t.port}
					inputmode="numeric"
					maxlength={5}
					bind:value={hostPort}
					disabled={!!busy}
					oninput={resetSuggestion}
				/>
			{/if}
			{#if mode !== 'off' && ips.length}
				<TextInput
					label={mode === 'http' ? t.httpPort : t.phonePort}
					inputmode="numeric"
					maxlength={5}
					bind:value={phonePort}
					disabled={!!busy}
					oninput={resetSuggestion}
				/>
			{/if}
		</div>
	</Disclosure>
	{#if mode === 'custom' && ips.length}
		<TextInput
			label={t.phoneName}
			hint={t.phoneNameHint}
			bind:value={hostname}
			disabled={!!busy}
			oninput={() => (error = '')}
		/>
		<div class="row">
			<Button disabled={!!busy} onclick={() => pick('chain')}>{t.phoneChain}</Button>
			{#if chain}<span class="address">{chain}</span>{/if}
		</div>
		<div class="row">
			<Button disabled={!!busy} onclick={() => pick('key')}>{t.phoneKey}</Button>
			{#if keyFile}<span class="address">{keyFile}</span>{/if}
		</div>
	{:else if mode === 'http' && ips.length}
		{#if goal !== 'photo'}<Checkbox
				label={t.httpLogin}
				bind:checked={
					() => allowLogin,
					(next) => {
						allowLogin = next;
						resetSuggestion();
					}
				}
				disabled={!!busy}
			/>{/if}
		<Callout tone="warning">{goal === 'login' ? t.httpLoginWarning : t.httpPhotosWarning}</Callout>
	{/if}
	{#if checking}<p role="status">{t.checkingPorts}</p>{/if}
{/snippet}
{#snippet controls()}
	{#if suggestion}
		<div class="row">
			<Button variant="primary" disabled={!!busy} onclick={acceptPorts}>{t.acceptPorts}</Button>
			<Button
				disabled={!!busy}
				onclick={() => {
					resetSuggestion();
					details = true;
				}}>{t.changePorts}</Button
			>
		</div>
	{:else}
		{@render start()}
	{/if}
{/snippet}
{#snippet start()}
	<Button
		variant="primary"
		icon={host ? undefined : Server}
		disabled={!!busy || incomplete}
		onclick={configure}
	>
		{!host ? t.start : mode === 'http' ? t.httpStart : t.phoneStart}
	</Button>
{/snippet}

<style>
	.group {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: var(--space-3);
		min-width: 0;
	}
	.row :global(.btn) {
		max-width: 100%;
	}
	p {
		margin: 0;
		color: var(--text-2);
	}
	.address {
		font-family: var(--font-mono);
		user-select: text;
		min-width: 0;
	}
</style>
