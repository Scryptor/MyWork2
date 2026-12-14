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
	import { lanIps, phoneOrigin } from '#lib/mobile/address.js';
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
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	let {
		connection,
		goal = 'computers',
		manage,
		busy,
		error = $bindable(''),
		onaction
	}: {
		connection: Exclude<NetworkStatus, { mode: 'client' }>;
		goal?: 'computers' | 'login' | 'photo';
		manage: boolean;
		busy: string;
		error: string;
		onaction: (operation: () => Promise<NetworkStatus | void>) => void;
	} = $props();

	const t = ru.network;
	const host = $derived(connection.mode === 'host' ? connection : null);
	const endpoint = $derived(host?.phone ?? host?.http);
	const problem = $derived(host?.phone_problem);
	const ips = $derived(lanIps(connection.addresses ?? []));
	const choices = $derived([
		...(!problem ? [{ value: 'http', label: t.phoneHttp }] : []),
		{ value: 'create', label: t.phoneHttps },
		{ value: 'custom', label: t.phoneOwn }
	]);
	let mode = $derived(
		goal === 'computers' ? 'off' : goal === 'photo' && !problem ? 'http' : 'create'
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

	function choose(value: string) {
		mode = value;
		resetSuggestion();
		allowLogin = false;
	}
	function parsePort(value: string) {
		if (!/^\d{1,5}$/.test(value) || Number(value) < 1 || Number(value) > 65535)
			throw new Error(t.badPort);
		return Number(value);
	}

	function configure() {
		if (incomplete) return;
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
				record('portsSuggested');
				suggestion = ports;
				return;
			}
			record('portsReady');
			if (value === null) return setHost(port);
			if (!ip) throw new Error(t.phoneNoAddress);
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
	{#if goal !== 'computers'}
		<div class="title">
			{#if host}<h2>{t.phoneTitle}</h2>{:else}<strong>{t.phoneTitle}</strong>{/if}
			<HelpHint title={t.phoneTitle} text={t.phoneHelp} />
		</div>
	{/if}
	{#if endpoint}
		{#if !ips.includes(endpoint.ip)}
			<Callout tone="warning">{host?.http ? t.httpLost : t.phoneLost}</Callout>
		{:else}
			<strong class="address">{phoneOrigin(endpoint)}</strong>
			{#if host?.phone}
				{#if host.phone.fingerprint}
					<p>{t.phoneActive}</p>
					<div class="fingerprint">
						{t.phoneFingerprint}
						<code class="address">{host.phone.fingerprint}</code>
					</div>
					{#if manage}
						<div><Button disabled={!!busy} onclick={save}>{t.phoneSave}</Button></div>
						{#if exported}<Callout tone="success">{t.phoneSaved(exported)}</Callout>{/if}
					{/if}
					<Disclosure title={t.phoneGuide} icon={ShieldCheck} inset>
						<Callout tone="warning">{t.phoneTrust}</Callout>
						<strong>{t.phoneIos}</strong>
						<p>{t.phoneIosInstall}</p>
						<p>{t.phoneIosTrust}</p>
						<strong>{t.phoneAndroid}</strong>
						<p>{t.phoneAndroidInstall}</p>
						<p>{t.phoneCheck}</p>
					</Disclosure>
				{:else}
					<p>{t.phoneCustomActive}</p>
				{/if}
			{:else if host?.http}
				<p>{host.http.photos_only ? t.httpPhotosOn : t.httpLoginOn}</p>
				<Callout tone="warning"
					>{host.http.photos_only ? t.httpPhotosWarning : t.httpLoginWarning}</Callout
				>
			{/if}
		{/if}
		{#if manage}<div>
				<Button disabled={!!busy} onclick={stop}>{host?.http ? t.httpStop : t.phoneStop}</Button>
			</div>{/if}
	{:else if manage}
		{#if problem}<Callout tone="warning">{problem}</Callout>{/if}
		{#if mode !== 'off'}
			{#if goal !== 'photo'}<div>
					<SegmentedControl
						label={t.phoneMode}
						options={choices}
						bind:value={() => mode, choose}
						disabled={!!busy}
					/>
				</div>{/if}
			<p>{mode === 'http' ? t.httpHint : mode === 'create' ? t.phoneHint : t.phoneCustom}</p>
			{#if !ips.length}
				<Callout tone="info">{t.phoneNoAddress}</Callout>
			{:else if ips.length > 1}
				<Select
					label={t.phoneIp}
					bind:value={
						() => ip,
						(next) => {
							ip = next;
							resetSuggestion();
						}
					}
					items={ips.map((value) => ({ value, label: value }))}
					disabled={!!busy}
				/>
				<p>{t.selectNetwork}</p>
			{/if}
		{/if}
		<Disclosure title={t.details} icon={Settings2} inset bind:expanded={details}>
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
					{#if ips.length === 1}<strong class="address">{ip}</strong>{/if}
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
			<Callout tone="warning">{goal === 'login' ? t.httpLoginWarning : t.httpPhotosWarning}</Callout
			>
		{/if}
		{#if checking}<p role="status">{t.checkingPorts}</p>{/if}
		{#if suggestion}
			<Callout tone="warning">
				{#if !host && suggestion.host !== Number(hostPort)}<p>
						{t.portSuggestion(t.host, Number(hostPort), suggestion.host)}
					</p>{/if}
				{#if suggestion.phone !== null && suggestion.phone !== Number(phonePort)}<p>
						{t.portSuggestion(t.phone, Number(phonePort), suggestion.phone)}
					</p>{/if}
			</Callout>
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
			<div class="row">
				{#if mode === 'off' || ips.length}{@render start()}{/if}
				{#if problem}<Button disabled={!!busy} onclick={stop}>{t.phoneStop}</Button>{/if}
			</div>
		{/if}
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
</div>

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
	.row,
	.title {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: var(--space-3);
		min-width: 0;
	}
	.title {
		align-items: center;
		gap: var(--space-1);
	}
	.row :global(.btn) {
		max-width: 100%;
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
	.fingerprint {
		color: var(--text-2);
	}
	.address {
		font-family: var(--font-mono);
		user-select: text;
		min-width: 0;
	}
	.fingerprint {
		display: grid;
		gap: var(--space-1);
		font-size: var(--text-sm);
	}
</style>
