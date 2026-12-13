<script lang="ts">
	import Download from '@lucide/svelte/icons/download';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { formatBytes } from '#lib/format/bytes.js';
	import { ru } from '#lib/i18n/ru.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import { releasePage } from '#lib/platform/updates.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import ProgressBar from '#lib/ui/ProgressBar.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import ReleaseNotes from './ReleaseNotes.svelte';
	import { updates } from './updates.svelte.js';

	let { manage, model = updates }: { manage: boolean; model?: typeof updates } = $props();

	const desktop = isTauri();
	const t = ru.updates;
	const channels = [
		{ value: 'stable', label: t.stable },
		{ value: 'preview', label: t.preview }
	];
	const info = $derived(model.status);
	const release = $derived(model.release);
	const canInstall = $derived(info?.mode === 'client' || (info?.mode === 'local' && manage));
	const total = $derived(model.progress?.total ?? release?.size);
	const busy = $derived(model.busy !== null);
	let confirm = $state(false);
	let manualOpen = $state(false);
	let historyVersion = $state<string | null>(null);
	// Путь к копии не должен пережить уход из настроек или смену пользователя.
	let prepared = $state<string | null | undefined>();

	onMount(() => {
		if (desktop) void model.open();
	});

	$effect(() => {
		if (info?.manual || model.error) manualOpen = true;
	});

	async function prepare() {
		prepared = undefined;
		prepared = await model.prepareManual(manage);
	}
</script>

<Card>
	<section class="updates" aria-label={t.title}>
		<h2>{t.title}</h2>
		{#if !desktop}
			<p>{t.browser}</p>
		{:else}
			{#if info}
				<p>{t.current(info.current)}</p>
			{/if}
			<div class="field">
				<span class="label">{t.channel}</span>
				<SegmentedControl
					label={t.channel}
					options={channels}
					size="sm"
					disabled={busy}
					bind:value={
						() => (model.preview ? 'preview' : 'stable'),
						(v) => {
							prepared = undefined;
							model.setPreview(v === 'preview');
						}
					}
				/>
			</div>
			{#if model.preview}
				<Callout tone="warning">{t.previewHint}</Callout>
			{/if}
			{#if !info?.manual}
				<Switch
					label={t.auto}
					hint={t.autoHint}
					bind:checked={() => model.automatic, model.setAutomatic}
				/>
			{/if}
			<div class="actions">
				<Button
					icon={RefreshCw}
					disabled={busy}
					onclick={() => {
						prepared = undefined;
						void model.check();
					}}>{t.check}</Button
				>
				{#if model.busy === 'check'}
					<span role="status">{t.checking}</span>
				{:else if model.checked && !release}
					<span role="status">{t.latest}</span>
				{/if}
			</div>
			{#if release}
				<div class="offer">
					<h3>{t.available(release.version)}</h3>
					{#if model.busy === 'download'}
						<p role="status">
							{t.downloading}
							{#if model.progress}
								{@const received = formatBytes(model.progress.received)}
								{total ? t.progress(received, formatBytes(total)) : received}
							{/if}
						</p>
						{#if total}<ProgressBar
								label={t.download}
								max={total}
								value={model.progress?.received ?? 0}
							/>{/if}
					{:else if model.ready}
						<p class="ready" role="status">{t.ready}</p>
						{#if canInstall && !info?.manual}
							<div class="actions">
								<Button variant="primary" disabled={busy} onclick={() => (confirm = true)}
									>{t.install}</Button
								>
							</div>
						{/if}
					{:else if !info?.manual}
						<div class="actions">
							<Button
								variant="primary"
								icon={Download}
								disabled={busy}
								onclick={() => void model.download()}>{t.download}</Button
							>
							{#if release.size}<span>{formatBytes(release.size)}</span>{/if}
						</div>
					{/if}
					{#key release.version}
						<ReleaseNotes notes={release.notes} compact fallbackUrl={release.url} />
					{/key}
				</div>
			{/if}
			{#if model.error}<Callout tone="danger">{model.error}</Callout>{/if}
			{#if info?.mode === 'host'}
				<Callout tone="warning">
					{t.host}
					<a href={resolve('settings/network')}>{t.network}</a>
				</Callout>
			{:else if info && !canInstall}
				<Callout tone="info">{t.restricted}</Callout>
			{:else if info}
				<details bind:open={manualOpen}>
					<summary>{t.manual}</summary>
					<div class="manual">
						{#if info.manual}<p>{info.manual}</p>{/if}
						<p>{info.mode === 'local' ? t.manualLocal : t.manualClient}</p>
						<div class="actions">
							<Button disabled={busy} onclick={() => void prepare()}>{t.prepare}</Button>
							{#if model.busy === 'prepare'}<span role="status">{t.preparing}</span>{/if}
						</div>
						{#if prepared !== undefined}
							<Callout tone="success">
								{#if prepared}<p>{t.backup}</p>
									<p>{prepared}</p>{/if}
								{t.prepared}
							</Callout>
						{/if}
						<ol>
							{#each t.platform[info.platform] as step (step)}
								<li>{step}</li>
							{/each}
						</ol>
						<p class="hint">{t.protect}</p>
						<Button href={releasePage(release?.url)}>{t.page}</Button>
					</div>
				</details>
			{/if}
			{#if info?.history?.length}
				<details class="history">
					<summary>{t.history}</summary>
					{#each info.history as entry (entry.version)}
						<details
							name="release-history"
							ontoggle={(event) => {
								if (event.currentTarget.open) historyVersion = entry.version;
								else if (historyVersion === entry.version) historyVersion = null;
							}}
						>
							<summary>{t.version(entry.version)}</summary>
							{#if historyVersion === entry.version}
								<ReleaseNotes notes={entry.notes} />
							{/if}
						</details>
					{/each}
				</details>
			{/if}
		{/if}
	</section>
</Card>

{#if release && canInstall}
	<ConfirmDialog
		bind:open={confirm}
		tone="primary"
		title={t.confirm(release.version)}
		description={t.before + ' ' + (info?.mode === 'client' ? t.client : t.local)}
		confirmLabel={t.confirmButton}
		onconfirm={() => model.install(manage)}
	>
		{#snippet details()}
			{#if model.busy === 'install'}<p role="status">{t.installing}</p>{/if}
		{/snippet}
	</ConfirmDialog>
{/if}

<style>
	.updates,
	.offer,
	.manual {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
		overflow-wrap: anywhere;
		font-size: var(--text-md);
	}
	.offer,
	details {
		padding-top: var(--space-3);
		border-top: 1px solid var(--border);
	}
	h2,
	h3,
	p {
		margin: 0;
	}
	h2 {
		font-size: var(--text-lg);
		font-weight: 600;
	}
	h3 {
		font-size: var(--text-md);
		font-weight: 600;
	}
	.field,
	.actions {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-3);
	}
	.label,
	.hint {
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	.ready {
		color: var(--success-text);
	}
	ol {
		margin: 0;
		padding-inline-start: var(--space-5);
	}
	li + li {
		margin-top: var(--space-2);
	}
	summary {
		font-weight: 500;
		cursor: pointer;
	}
	.history details {
		margin-top: var(--space-3);
		margin-inline-start: var(--space-3);
	}
	.history details[open] summary {
		color: var(--accent-text);
		margin-bottom: var(--space-3);
	}
	.manual {
		margin-top: var(--space-3);
		align-items: flex-start;
	}
	a {
		color: inherit;
	}
</style>
