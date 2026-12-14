<script lang="ts">
	import { plainNetwork } from '#lib/mobile/transport.js';
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { ApiError } from '#lib/api/client.js';
	import { redeemLogin } from '#lib/api/mobile.js';
	import { revokeToken } from '#lib/api/auth.js';
	import { clearToken, getToken, setToken } from '#lib/api/session.js';
	import { resetSession } from '#lib/app/session-reset.js';
	import { saveLogin } from '#lib/app/login.js';
	import { takeCode } from '#lib/mobile/fragment.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import '#lib/app/page-card.css';

	const t = ru.mobile;
	const existing = getToken() !== null;
	let code = $state<string | null>(null);
	let pin = $state('');
	const plain = plainNetwork();
	let remember = $state(!plain && !existing);
	let busy = $state(false);
	let error = $state('');
	function readInvitation() {
		const next = takeCode();
		if (busy) return;
		code = next;
		pin = '';
		error = next ? '' : t.invalid;
	}

	onMount(() => {
		readInvitation();
		// В той же вкладке второй QR меняет только часть адреса после #.
		window.addEventListener('hashchange', readInvitation);
		return () => window.removeEventListener('hashchange', readInvitation);
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!code || busy || !/^\d{6}$/.test(pin)) return;
		busy = true;
		try {
			const session = await redeemLogin(code, pin);
			const previous = getToken();
			resetSession();
			if (previous && !remember) clearToken();
			setToken(session.token, remember, session.user.id);
			if (previous) void revokeToken(previous);
			saveLogin(session.user.login);
			await goto(resolve('orders'), { replaceState: true });
		} catch (e) {
			error = e instanceof ApiError && e.code === 'network' ? t.offline : t.invalid;
			code = null;
		} finally {
			pin = '';
			busy = false;
		}
	}
</script>

<svelte:head><title>{t.title}</title><meta name="referrer" content="same-origin" /></svelte:head>
<main class="mw-page-center" tabindex="-1">
	<form class="mw-page-card" novalidate onsubmit={submit}>
		<h1>{t.title}</h1>
		{#if error}
			<Callout tone="danger">{error}</Callout>
		{:else if code}
			<p>{t.prompt}</p>
			{#if plain}<Callout tone="warning">{ru.auth.httpPair}</Callout>{/if}
			{#if existing}<Callout tone="warning">{t.existing}</Callout>{/if}
			<TextInput
				label={t.pin}
				bind:value={pin}
				inputmode="numeric"
				autocomplete="one-time-code"
				maxlength={6}
				size="md"
				disabled={busy}
			/>
			<Checkbox label={ru.auth.remember} bind:checked={remember} disabled={busy} />
			<Button type="submit" variant="primary" size="lg" {busy} disabled={!/^\d{6}$/.test(pin)}
				>{ru.auth.submit}</Button
			>
		{/if}
		<Button variant="ghost" size="lg" href={resolve('login')} disabled={busy}>{t.password}</Button>
	</form>
</main>
