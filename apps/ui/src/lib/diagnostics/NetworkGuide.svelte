<script lang="ts">
	import { onMount } from 'svelte';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import Copy from '@lucide/svelte/icons/copy';
	import ExternalLink from '@lucide/svelte/icons/external-link';
	import { app } from '#lib/app/context.svelte.js';
	import { getToken } from '#lib/api/session.js';
	import { ru } from '#lib/i18n/ru.js';
	import {
		diagnosticsStatus,
		onDiagnosticsKitUpdated,
		openDiagnosticsPage,
		status,
		type DiagnosticStatus
	} from '#lib/platform/network.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import Button from '#lib/ui/Button.svelte';
	import PageAddress from './PageAddress.svelte';
	import { inbox } from './inbox.svelte.js';

	const t = ru.pcDiagnostics;
	const pc = ru.network.pc;
	const manage = $derived(
		inbox.active &&
			isTauri() &&
			!app.me.open_mode &&
			app.can('settings_manage') &&
			app.can('users_manage')
	);
	let current = $state.raw<DiagnosticStatus>();
	let busy = $state(false);
	let opening = $state(false);
	let revision = $state(0);
	let problem = $state('');
	let copied = $state('');

	onMount(() =>
		onDiagnosticsKitUpdated((installed) => {
			if (current) current = { ...current, package: installed, package_problem: null };
		})
	);

	$effect(() => {
		void revision;
		void inbox.sync;
		const token = getToken();
		let live = true;
		async function read() {
			if (!manage || !token) {
				current = undefined;
				busy = false;
				problem = copied = '';
				return;
			}
			busy = true;
			try {
				const connection = await status();
				if (!live || !manage || token !== getToken()) return;
				const data = connection.mode === 'host' ? await diagnosticsStatus() : undefined;
				if (!live || !manage || token !== getToken()) return;
				if (current?.page_url !== data?.page_url) copied = '';
				current = data;
				problem = '';
			} catch (reason) {
				if (!live) return;
				current = undefined;
				problem = reason instanceof Error ? reason.message : ru.platform.failed;
			} finally {
				if (live) {
					if (token !== getToken()) current = undefined;
					busy = false;
				}
			}
		}
		void read();
		return () => {
			live = false;
		};
	});

	async function openPage(link: string) {
		opening = true;
		try {
			await openDiagnosticsPage();
		} catch (reason) {
			if (current?.page_url !== link) return;
			current = undefined;
			problem = reason instanceof Error ? reason.message : ru.platform.failed;
		} finally {
			opening = false;
		}
	}

	async function copy(link: string) {
		try {
			await navigator.clipboard.writeText(link);
			if (current?.page_url === link) copied = pc.copied;
		} catch {
			if (current?.page_url === link) copied = pc.copyError;
		}
	}
</script>

<section aria-label={t.network}>
	<div class="line">
		<strong>{pc.share}</strong>
		{#if manage}
			<Button variant="ghost" size="sm" icon={RefreshCw} {busy} onclick={() => revision++}
				>{pc.refresh}</Button
			>
		{/if}
	</div>
	{#if manage && current}
		{#if current.problem}<p>{current.problem}</p>{/if}
		{#if current.page_url}
			{@const link = current.page_url}
			<PageAddress {link}>
				<p>{current.package ? t.networkDownload : pc.notInstalled}</p>
				<div class="line">
					<Button icon={Copy} size="sm" onclick={() => copy(link)}>{pc.copy}</Button>
					<Button icon={ExternalLink} size="sm" busy={opening} onclick={() => openPage(link)}
						>{pc.open}</Button
					>
					{#if copied}<span role="status">{copied}</span>{/if}
				</div>
			</PageAddress>
		{:else}
			<p>{t.enablePage}</p>
		{/if}
		<strong>{pc.source}</strong>
		{#if current.receive_address}
			<div class="line"><code>{current.receive_address}</code><b>{current.code}</b></div>
			<p>{t.networkSend}</p>
		{:else}<p>{t.enableReceive}</p>{/if}
		{#if !current.page_url || !current.receive_address}<p>{t.networkPath}</p>{/if}
	{:else if busy}
		<p role="status">{ru.common.loading}</p>
	{:else}
		{#if problem}<p role="alert">{problem}</p>{/if}
		<p>{t.networkPath} {t.networkSetup}</p>
		<p>{t.networkSend}</p>
	{/if}
</section>

<style>
	section {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-3);
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		overflow-wrap: anywhere;
	}
	.line {
		display: flex;
		gap: var(--space-2);
		align-items: center;
		flex-wrap: wrap;
	}
	.line :global(.btn) {
		max-width: 100%;
	}
	.line:first-child {
		justify-content: space-between;
	}
	p {
		margin: 0;
		color: var(--text-2);
	}
	p[role='alert'] {
		color: var(--danger-text);
	}
	code,
	b {
		font-family: var(--font-mono);
		user-select: all;
	}
	b {
		color: var(--accent-text);
	}
</style>
