<script lang="ts">
	import { untrack } from 'svelte';
	import Settings2 from '@lucide/svelte/icons/settings-2';
	import QrCode from '@lucide/svelte/icons/qr-code';
	import { phoneAccess as p } from '#lib/i18n/phone-access.js';
	import { ru } from '#lib/i18n/ru.js';
	import { phoneOrigin } from '#lib/mobile/address.js';
	import type { LanHttp, PhoneStatus } from '#lib/platform/network.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import WizardStep from '#lib/ui/WizardStep.svelte';

	let {
		endpoint,
		manage,
		busy,
		started,
		username,
		exported,
		onsave,
		onstop,
		onlogin,
		onfinish
	}: {
		endpoint: LanHttp | PhoneStatus;
		manage: boolean;
		busy: boolean;
		started: boolean;
		username?: string;
		exported: string | null;
		onsave: () => void;
		onstop: () => void;
		onlogin?: () => void;
		onfinish?: () => void;
	} = $props();
	const t = ru.network;
	const http = $derived('photos_only' in endpoint);
	const photos = $derived('photos_only' in endpoint && endpoint.photos_only);
	const fingerprint = $derived('fingerprint' in endpoint && endpoint.fingerprint);
	let install = $state(untrack(() => !!fingerprint && started));
	let device = $state<'ios' | 'android'>();
	const total = $derived(fingerprint ? 5 : 3);
</script>

<WizardStep
	step={install ? (device ? 4 : 3) : total}
	{total}
	progress={started}
	title={install
		? device
			? p.installOn(device === 'ios' ? t.phoneIos : t.phoneAndroid)
			: p.install
		: photos
			? p.photoReady
			: p.ready}
	hint={install ? (device ? undefined : p.why) : photos ? p.photoNext : p.pair}
	{busy}
	onback={install && device
		? () => (device = undefined)
		: install && !started
			? () => (install = false)
			: undefined}
>
	{#if install && fingerprint}
		{#if !device}<p>{manage ? p.transfer : p.ask}</p>
			{#if manage}
				<div><Button disabled={busy} onclick={onsave}>{t.phoneSave}</Button></div>
				{#if exported}<Callout tone="success">{t.phoneSaved(exported)}</Callout>{/if}
			{/if}
			<strong>{p.platform}</strong>
			<div class="row">
				<Button onclick={() => (device = 'ios')}>{t.phoneIos}</Button><Button
					onclick={() => (device = 'android')}>{t.phoneAndroid}</Button
				>
			</div>
		{/if}
		<Callout tone="warning">{p.trust}</Callout>
		<div class="fingerprint">{t.phoneFingerprint}<code>{fingerprint}</code></div>
		{#if device === 'ios'}<p>{t.phoneIosInstall}</p>
			<p>{t.phoneIosTrust}</p>
		{:else if device === 'android'}<p>{t.phoneAndroidInstall}</p>{/if}
		{#if device}<p>{p.check}</p>{/if}
		<strong class="address">{phoneOrigin(endpoint)}</strong>
	{:else}
		{#if photos}
			<p>{t.httpPhotosOn}</p>
		{:else}
			{#if fingerprint}
				<div><Button onclick={() => (install = true)} disabled={busy}>{t.phoneGuide}</Button></div>
			{:else if !http}<p>{t.phoneCustomActive}</p>{/if}
			<p>{username ? t.account(username) : ru.mobile.intro}</p>
		{/if}
		<strong class="address">{phoneOrigin(endpoint)}</strong>
		{#if http}<Callout tone="warning">{photos ? t.httpPhotosWarning : t.httpLoginWarning}</Callout
			>{/if}
	{/if}

	{#snippet actions()}
		{#if install}
			<Button
				variant={device ? 'primary' : 'ghost'}
				disabled={busy}
				onclick={() => {
					install = false;
					device = undefined;
				}}>{p.installed}</Button
			>
		{:else if photos}
			<Button variant="primary" disabled={busy} onclick={onfinish}>{p.done}</Button>
		{:else}
			<Button variant="primary" icon={QrCode} disabled={busy} onclick={onlogin}
				>{ru.mobile.connect}</Button
			>
		{/if}
	{/snippet}
</WizardStep>
{#if manage}
	<Disclosure title={p.manage} icon={Settings2} inset>
		<p>{p.change}</p>
		<div><Button disabled={busy} onclick={onstop}>{http ? t.httpStop : t.phoneStop}</Button></div>
	</Disclosure>
{/if}

<style>
	p {
		margin: 0;
		color: var(--text-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.fingerprint {
		display: grid;
		gap: var(--space-1);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	code,
	.address {
		font-family: var(--font-mono);
		user-select: text;
		overflow-wrap: anywhere;
	}
</style>
