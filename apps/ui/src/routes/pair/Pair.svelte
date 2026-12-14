<script lang="ts">
	import { plainNetwork } from '#lib/mobile/transport.js';
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { ApiError } from '#lib/api/client.js';
	import { redeemLogin } from '#lib/api/mobile.js';
	import { revokeToken } from '#lib/api/auth.js';
	import { clearToken, getToken, setToken } from '#lib/api/session.js';
	import { resetSession } from '#lib/app/session-reset.js';
	import { saveLogin } from '#lib/app/login.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import PairingCode from '#lib/mobile/PairingCode.svelte';
	import SupportJournal from '#lib/support/SupportJournal.svelte';
	import { recordSupport } from '#lib/support/journal.js';

	let { initialCode }: { initialCode: string | null } = $props();

	const t = ru.mobile;
	const existing = getToken() !== null;
	let pin = $state('');
	const plain = plainNetwork();
	let remember = $state(!plain && !existing);
	let busy = $state(false);
	let error = $state('');
	let destroyed = false;
	onDestroy(() => {
		destroyed = true;
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!initialCode || error || busy || destroyed || !/^\d{6}$/.test(pin)) return;
		busy = true;
		try {
			const session = await redeemLogin(initialCode, pin);
			if (destroyed) {
				// Пока шёл запрос, на телефоне уже открыли другое приглашение.
				void revokeToken(session.token);
				return;
			}
			const previous = getToken();
			resetSession();
			if (previous && !remember) clearToken();
			setToken(session.token, remember, session.user.id);
			if (previous) void revokeToken(previous);
			saveLogin(session.user.login);
			recordSupport('signedIn');
			await goto(resolve('orders'), { replaceState: true });
		} catch (e) {
			if (e instanceof ApiError && e.status === 429)
				error = ru.auth.tooManyAttempts(e.body?.retry_after_secs ?? 60) + '. ' + t.retryAfterLimit;
			else error = e instanceof ApiError && e.code === 'network' ? t.offline : t.invalid;
		} finally {
			pin = '';
			busy = false;
		}
	}
</script>

<svelte:head><title>{t.title}</title></svelte:head>
<main class="mw-page-center" tabindex="-1">
	<form class="mw-page-card" novalidate onsubmit={submit}>
		<h1>{t.title}</h1>
		{#if error || !initialCode}
			<Callout tone="danger">{error || t.invalid}</Callout>
			<SupportJournal section="phone" />
		{:else}
			<p>{t.prompt}</p>
			{#if plain}<Callout tone="warning">{ru.auth.httpPair}</Callout>{/if}
			{#if existing}<Callout tone="warning">{t.existing}</Callout>{/if}
			<PairingCode label={t.pin} bind:value={pin} disabled={busy} />
			<Checkbox label={ru.auth.remember} bind:checked={remember} disabled={busy} />
			<Button type="submit" variant="primary" size="lg" {busy} disabled={!/^\d{6}$/.test(pin)}
				>{ru.auth.submit}</Button
			>
		{/if}
		<Button variant="ghost" size="lg" href={resolve('login')} disabled={busy}>{t.password}</Button>
	</form>
</main>
