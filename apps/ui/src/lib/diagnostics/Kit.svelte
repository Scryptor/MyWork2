<script lang="ts">
	import { onMount } from 'svelte';
	import BookOpen from '@lucide/svelte/icons/book-open';
	import Download from '@lucide/svelte/icons/download';
	import Network from '@lucide/svelte/icons/network';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import Usb from '@lucide/svelte/icons/usb';
	import { ru } from '#lib/i18n/ru.js';
	import {
		diagnosticsKit,
		onDiagnosticsKitUpdated,
		updateDiagnosticsKit,
		type DiagnosticKit
	} from '#lib/platform/network.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import { inbox } from './inbox.svelte.js';
	import NetworkGuide from './NetworkGuide.svelte';

	const t = ru.pcDiagnostics;
	const desktop = isTauri();
	const guideId = $props.id();
	const zip =
		'https://github.com/Scryptor/MyWork2/releases/download/v3.0.0/MyWorkDiagnostics-0.2.0-win-x64-trial.zip';
	const wiki = 'https://github.com/Scryptor/MyWork2/wiki/Диагностика-ПК';
	type Action = 'read' | 'usb' | 'zip' | 'update';
	let kit = $state.raw<DiagnosticKit | null>(null);
	let local = $state<'read' | 'update' | null>(desktop ? 'read' : null);
	const busy = $derived(local ?? inbox.exporting);
	let network = $state(false);
	let error = $state('');
	let message = $state('');

	async function run(action: Action) {
		error = message = '';
		if (action === 'usb' || action === 'zip') return inbox.saveKit(action);
		local = action;
		try {
			if (action === 'read') {
				const initial = await diagnosticsKit();
				// За время чтения могло завершиться обновление из другой вкладки.
				kit ??= initial;
			} else {
				inbox.clearExportResult();
				const previous = kit?.version;
				const installed = await updateDiagnosticsKit();
				message = t.kitUpdated(installed.version, previous);
			}
		} catch (reason) {
			error = reason instanceof Error ? reason.message : ru.platform.failed;
		} finally {
			local = null;
		}
	}
	onMount(() => {
		if (!desktop) return;
		void run('read');
		return onDiagnosticsKitUpdated((installed) => {
			kit = installed;
		});
	});
</script>

{#if busy === 'read'}
	<div class="line" role="status"><Spinner size="sm" />{ru.common.loading}</div>
{:else}
	<div class="info">
		<div class="line">
			<strong>MyWork Diagnostics {kit?.version ?? '0.2.0'}</strong>
			<span>Windows x64</span>
			{#if desktop}
				<Button
					variant="ghost"
					size="sm"
					title={t.updateHint}
					icon={RefreshCw}
					disabled={!!busy}
					busy={busy === 'update'}
					onclick={() => run('update')}>{t.checkUpdate}</Button
				>
			{/if}
		</div>
		{#if !kit?.signed}<span class="trial">{t.trial}</span>{/if}
	</div>
	<p>{kit ? t.toUsb : t.unpack} <b>MyWorkDiagnostics.exe</b> {t.run}</p>
	<div class="line actions">
		{#if kit}
			<Button
				variant="primary"
				icon={Usb}
				aria-label={t.saveUsb}
				disabled={!!busy}
				busy={busy === 'usb'}
				onclick={() => run('usb')}>{t.saveUsb}</Button
			>
			<Button
				icon={Download}
				aria-label={t.saveZip}
				disabled={!!busy}
				busy={busy === 'zip'}
				onclick={() => run('zip')}>{t.saveZip}</Button
			>
		{:else}
			<Button icon={Download} variant="primary" href={zip}>{t.saveZip}</Button>
		{/if}
		<Button
			icon={Network}
			aria-expanded={network}
			aria-controls={guideId}
			onclick={() => (network = !network)}>{t.network}</Button
		>
		<Button icon={BookOpen} variant="ghost" href={wiki}>{t.help}</Button>
	</div>
	{#if error}
		<Callout tone="danger">{error}</Callout>
	{:else if message}
		<Callout tone="success">{message}</Callout>
	{/if}
	<div id={guideId} hidden={!network}>
		{#if network}<NetworkGuide />{/if}
	</div>
{/if}

<style>
	.line {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-2);
	}
	.info,
	p {
		margin: 0;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	strong,
	b {
		color: var(--text);
		font-weight: 600;
	}
	.info .line > span {
		border-inline-start: 1px solid var(--border-strong);
		padding-inline-start: var(--space-2);
	}
	.info .line :global(.btn) {
		margin-inline-start: auto;
		color: var(--accent-text);
	}
	.trial {
		font-size: var(--text-sm);
		color: var(--warning-text);
	}
	:global([data-width='xs']) .line :global(.btn) {
		max-width: 100%;
		height: auto;
		min-height: var(--control-md);
		white-space: normal;
	}
	:global([data-width='xs']) .info .line :global(.btn) {
		margin-inline-start: 0;
		padding: 0;
	}
</style>
