<script lang="ts">
	import { onMount } from 'svelte';
	import Copy from '@lucide/svelte/icons/copy';
	import ExternalLink from '@lucide/svelte/icons/external-link';
	import FileArchive from '@lucide/svelte/icons/file-archive';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import PageAddress from '#lib/diagnostics/PageAddress.svelte';
	import { getToken } from '#lib/api/session.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { onSessionReset, sessionEpoch } from '#lib/app/session-reset.js';
	import { ru } from '#lib/i18n/ru.js';
	import {
		configureDiagnostics,
		diagnosticsStatus,
		installDiagnosticsPackage,
		onDiagnosticsKitUpdated,
		openDiagnosticsPage,
		updateDiagnosticsKit,
		type DiagnosticAdapter,
		type DiagnosticStatus
	} from '#lib/platform/network.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	const t = ru.network.pc;
	const kit = ru.pcDiagnostics;
	let { onbusy }: { onbusy?: (value: boolean) => void } = $props();
	type Action = 'refresh' | 'apply' | 'install' | 'update' | 'open' | 'copy';
	let current = $state.raw<DiagnosticStatus>();
	let busy = $state<Action>();
	let last = $state<Action>('refresh');
	let error = $state('');
	let message = $state('');
	let selected = $state<string | null>(null);
	let port = $state('');
	let share = $state(false);
	let receive = $state(false);
	let active = false;

	const key = (a: DiagnosticAdapter) =>
		a.ip + '/' + a.mask + '/' + (a.interface_id?.join('.') ?? '');
	const options = $derived(
		(current?.adapters ?? []).map((a) => ({
			value: key(a),
			label: a.ip + ' (' + t.mask + ' ' + a.mask + ')'
		}))
	);
	const adapter = $derived(current?.adapters.find((a) => key(a) === selected) ?? null);
	const portValid = $derived(/^\d{1,5}$/.test(port) && Number(port) > 0 && Number(port) <= 65535);
	const changed = $derived(
		!!current &&
			(current.config.receive !== receive ||
				current.config.share !== share ||
				(share && current.config.port !== Number(port)) ||
				(current.config.adapter ? key(current.config.adapter) : null) !== selected)
	);
	const valid = $derived((!!adapter || (!receive && !share)) && (!share || portValid));
	const disabled = $derived(!!busy);

	function update(value: DiagnosticStatus, keepForm = false) {
		current = value;
		if (keepForm) return;
		const item = value.config.adapter;
		selected = item && value.adapters.some((a) => key(a) === key(item)) ? key(item) : null;
		receive = value.config.receive;
		share = value.config.share;
		port = String(value.config.port);
	}

	async function run(action: Action) {
		if (busy || !active) return;
		const epoch = sessionEpoch();
		const token = getToken();
		const live = () => active && epoch === sessionEpoch() && token === getToken();
		busy = action;
		last = action;
		onbusy?.(true);
		message = error = '';
		let reading = action === 'refresh';
		try {
			if (action === 'refresh') {
				const next = await diagnosticsStatus();
				if (live()) update(next);
			} else if (action === 'apply' && valid && current) {
				const next = await configureDiagnostics({
					adapter,
					share,
					receive,
					port: share ? Number(port) : current.config.port || 37410
				});
				if (live()) {
					update(next);
					message = t.saved;
				}
			} else if (action === 'install') {
				const next = await installDiagnosticsPackage();
				if (live() && next) {
					update(next, changed);
					message = t.checked;
				}
			} else if (action === 'update') {
				const previous = current?.package?.version;
				const installed = await updateDiagnosticsKit();
				if (!live()) return;
				// Отдельная команда обновляет только локальный комплект. Для адресов
				// и сведений о раздаче ещё раз проверяем права и состояние хоста.
				reading = true;
				const next = await diagnosticsStatus();
				if (live()) {
					update(next, changed);
					message = kit.kitUpdated(installed.version, previous);
				}
			} else if (current?.page_url && action === 'open') {
				await openDiagnosticsPage();
			} else if (current?.page_url && action === 'copy') {
				await navigator.clipboard.writeText(current.page_url);
				if (live()) message = t.copied;
			}
		} catch (reason) {
			if (!live()) return;
			if (reading) current = undefined;
			else if (action !== 'copy') {
				try {
					const next = await diagnosticsStatus();
					if (!live()) return;
					update(next, changed);
				} catch {
					if (!live()) return;
					current = undefined;
				}
			}
			error =
				action === 'copy'
					? t.copyError
					: reason instanceof Error
						? reason.message
						: ru.platform.failed;
		} finally {
			if (active) {
				if (!live()) current = undefined;
				busy = undefined;
				onbusy?.(false);
			}
		}
	}

	onMount(() => {
		active = true;
		void run('refresh');
		const unsubscribe = onDiagnosticsKitUpdated((installed) => {
			if (active && current) current = { ...current, package: installed, package_problem: null };
		});
		const off = onSessionReset(() => {
			active = false;
			current = undefined;
			onbusy?.(false);
		});
		return () => {
			active = false;
			off();
			unsubscribe();
			onbusy?.(false);
		};
	});
</script>

{#snippet feedback()}
	{#if error}<Callout tone="danger">{error}</Callout>
	{:else if message && (last !== 'apply' || !changed)}
		<p role="status" class="result">{message}</p>
	{/if}
{/snippet}

<section class="layout" aria-label={t.title}>
	<div class="bar">
		<h2>{t.title}</h2>
		<Button
			icon={RefreshCw}
			variant="ghost"
			size="sm"
			{disabled}
			busy={busy === 'refresh'}
			onclick={() => run('refresh')}>{t.refresh}</Button
		>
	</div>
	{#if last === 'refresh' || !current}{@render feedback()}{/if}
	{#if current}
		<p>{t.trusted}</p>
		{#if current.problem}<Callout tone="warning">{current.problem}</Callout>{/if}
		<div class="inputs">
			<Select
				label={t.adapter}
				items={options}
				selectedLabel={display.phone ? adapter?.ip : undefined}
				hint={display.phone && adapter ? t.networkMask(adapter.mask) : undefined}
				disabled={disabled || !options.length}
				bind:value={selected}
			/>
			<TextInput
				label={t.port}
				inputmode="numeric"
				bind:value={port}
				disabled={disabled || !share}
				error={share && !portValid ? t.portError : undefined}
			/>
		</div>
		<div class="switches">
			<Switch label={t.receive} bind:checked={receive} {disabled} />
			<Switch label={t.share} bind:checked={share} {disabled} />
		</div>
		{#if !options.length && (receive || share)}<p>{t.noAdapter}</p>{/if}
		<div class="actions">
			<Button
				variant="primary"
				disabled={disabled || !valid || (!changed && !current.problem)}
				busy={busy === 'apply'}
				onclick={() => run('apply')}>{t.apply}</Button
			>
			{#if changed}<p>{t.unsaved}</p>{/if}
		</div>
		{#if last === 'apply'}{@render feedback()}{/if}

		<div class="part">
			<h3>{t.source}</h3>
			{#if current.receive_address}
				<strong class="address">{current.receive_address}</strong>
				<p>{t.compare}</p>
				<strong class="code">{current.code}</strong>
				<div class="hash">
					<span>{t.certificate}</span>
					<code>{current.fingerprint}</code>
				</div>
			{:else}<p>{t.noReceive}</p>{/if}
		</div>
		<section class="part" aria-label={t.share}>
			<h3>{t.download}</h3>
			{#snippet pageActions()}
				<div class="actions">
					<Button icon={Copy} disabled={disabled || !current?.page_url} onclick={() => run('copy')}
						>{t.copy}</Button
					>
					<Button
						icon={ExternalLink}
						disabled={disabled || !current?.page_url}
						onclick={() => run('open')}>{t.open}</Button
					>
				</div>
				{#if last === 'copy' || last === 'open'}{@render feedback()}{/if}
			{/snippet}
			{#if current.page_url}
				<PageAddress link={current.page_url}>
					<p>{current.package ? kit.networkDownload : t.notInstalled}</p>
					{@render pageActions()}
				</PageAddress>
			{:else}
				<p>{t.noPage}</p>
				{@render pageActions()}
			{/if}
		</section>
		<div class="part">
			<div class="bar">
				<h3>{t.zip}</h3>
				<div class="actions">
					<Button icon={RefreshCw} {disabled} busy={busy === 'update'} onclick={() => run('update')}
						>{kit.checkUpdate}</Button
					>
					<Button
						icon={FileArchive}
						{disabled}
						busy={busy === 'install'}
						onclick={() => run('install')}>{current.package ? t.replace : t.select}</Button
					>
				</div>
			</div>
			<p>{kit.updateHint}</p>
			{#if last === 'install' || last === 'update'}{@render feedback()}{/if}
			{#if current.package}
				<strong>{t.version(current.package.version, current.package.size)}</strong>
				<p>{current.package.signed ? t.signed : t.trial}</p>
				<div class="hash">
					<span>{t.digest}</span>
					<code class="digest">{current.package.sha256}</code>
				</div>
			{:else if current.package_problem}
				<Callout tone="warning">{current.package_problem}</Callout>
			{:else}<p>{t.notInstalled}</p>{/if}
		</div>
	{:else if busy}
		<p role="status">{ru.common.loading}</p>
	{/if}
</section>

<style>
	.layout,
	.part,
	.hash {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	h2,
	h3,
	p {
		margin: 0;
	}
	h2,
	h3 {
		font-weight: 600;
	}
	h2 {
		font-size: var(--text-lg);
	}
	h3 {
		font-size: var(--text-md);
	}
	p,
	.hash span {
		color: var(--text-2);
	}
	.part {
		padding-top: var(--space-4);
		border-top: 1px solid var(--border);
		gap: var(--space-2);
	}
	.inputs {
		display: grid;
		grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
		gap: var(--space-3);
	}
	.bar,
	.switches,
	.actions {
		display: flex;
		gap: var(--space-2);
		align-items: center;
		flex-wrap: wrap;
	}
	.switches {
		column-gap: var(--space-5);
	}
	.bar {
		justify-content: space-between;
	}
	.actions p,
	.hash {
		font-size: var(--text-sm);
	}
	.actions p {
		flex: 1 1 16em;
	}
	.hash {
		gap: var(--space-1);
	}
	.address,
	code,
	.code {
		font-family: var(--font-mono);
		user-select: all;
		overflow-wrap: anywhere;
	}
	.code {
		font-size: var(--text-2xl);
		color: var(--accent-text);
		font-weight: 600;
		line-height: 1.3;
	}
	code {
		max-width: 32.4ch;
		display: block;
	}
	.digest {
		text-transform: uppercase;
	}
	.result {
		color: var(--accent-text);
	}
	:global([data-width='xs']) .inputs {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='xs']) .code {
		font-size: var(--text-xl);
		text-wrap: balance;
	}
</style>
