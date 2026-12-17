<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { onDestroy } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import { unlockVps, type UnlockMethod } from '#lib/platform/vps-unlock.js';
	import { errorCode, vpsError } from '#lib/settings/vps/errors.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	let { viaHttps }: { viaHttps: boolean } = $props();
	const t = ru.vps;
	const methods = [
		{ value: 'saved' as const, label: 'Сохранённый вход' },
		{ value: 'password' as const, label: t.password },
		{ value: 'file' as const, label: t.key }
	];
	let method = $state<UnlockMethod>('saved');
	let locked = $state(false);
	let start = $state(false);
	let sudo = $state('');
	let sudoRequired = $state(false);
	let secret = $state('');
	let busy = $state(false);
	let error = $state('');
	let disposed = false;
	const needsInput = $derived(method === 'password' || locked);
	const disabled = $derived(busy || (sudoRequired && !sudo) || (needsInput && !secret));
	const label = $derived(start ? 'Запустить MyWork на VPS' : t.loginSsh);

	onDestroy(() => {
		disposed = true;
		sudo = '';
		secret = '';
	});

	function select(value: UnlockMethod) {
		method = value;
		locked = false;
		sudo = '';
		sudoRequired = false;
		secret = '';
		error = '';
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (disabled) return;
		busy = true;
		error = '';
		try {
			const result = unlockVps(method, secret, start, sudo);
			sudo = '';
			secret = '';
			await result;
			if (!disposed) await goto(resolve('orders'), { replaceState: true });
		} catch (reason) {
			if (disposed) return;
			if ((reason instanceof Error ? reason.message : reason) === 'start_required') {
				start = true;
				if (method === 'saved') select('password');
				return;
			}
			const code = errorCode(reason);
			if (code === 'sudo_required' || code === 'sudo_denied') {
				sudoRequired = true;
				error =
					code === 'sudo_denied'
						? 'Сервер отклонил пароль sudo. Проверьте пароль и права пользователя на VPS.'
						: 'Для запуска службы нужен пароль sudo пользователя VPS.';
				return;
			}
			if (code === 'key_locked' && method !== 'password') locked = true;
			if (code === 'key_only') select('file');
			if (code === 'occupied' && start) {
				start = false;
				error =
					'Внутренний порт MyWork занят. Попросите администратора проверить службу и освободить порт. Затем повторите вход по SSH.';
				return;
			}
			error = vpsError(reason);
		} finally {
			busy = false;
		}
	}
</script>

<form autocomplete="off" onsubmit={submit}>
	<p>Введённые здесь пароли не сохраняются.</p>
	{#if viaHttps}
		<p>
			Если HTTPS недоступен, программа переключится на SSH и перезапустится. Без сохранённого входа
			потребуется ещё раз ввести пароль или выбрать ключ.
		</p>
	{/if}
	{#if start}
		<Callout tone="warning"
			>VPS отвечает по SSH, но MyWork недоступен. Войдите заново, чтобы запустить службу, если она
			остановлена. Если срок сертификата истёк, после входа обновите HTTPS в разделе «Настройки →
			Сеть → Мой сервер».</Callout
		>
	{/if}
	<div>
		<SegmentedControl
			label={t.method}
			options={start ? methods.slice(1) : methods}
			disabled={busy}
			bind:value={() => method, select}
		/>
	</div>
	{#if method === 'file'}
		<p>После нажатия «{label}» выберите файл закрытого ключа OpenSSH.</p>
	{/if}
	{#if needsInput}
		<TextInput
			label={method === 'password' ? t.sshPassword : t.passphrase}
			bind:value={secret}
			type="password"
			autocomplete="off"
			disabled={busy}
			revealable
		/>
	{/if}
	{#if sudoRequired}
		<TextInput
			label={t.sudo}
			bind:value={sudo}
			type="password"
			autocomplete="off"
			disabled={busy}
			revealable
		/>
	{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	<Button type="submit" variant="primary" {busy} {disabled}>{label}</Button>
</form>

<style>
	form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding-top: var(--space-2);
	}
	p {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
</style>
