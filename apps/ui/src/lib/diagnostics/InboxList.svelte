<script lang="ts">
	import { onDestroy, tick, untrack } from 'svelte';
	import InboxIcon from '@lucide/svelte/icons/inbox';
	import Laptop from '@lucide/svelte/icons/laptop';
	import Clock3 from '@lucide/svelte/icons/clock-3';
	import MonitorCheck from '@lucide/svelte/icons/monitor-check';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import FileUp from '@lucide/svelte/icons/file-up';
	import { ru } from '#lib/i18n/ru.js';
	import { errorReason } from '#lib/api/client.js';
	import { importDiagnostic } from '#lib/api/diagnostics.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Tabs from '#lib/ui/Tabs.svelte';
	import Kit from './Kit.svelte';
	import { inbox, lostAccess } from './inbox.svelte.js';
	import { fileProblem } from './review.js';
	import { createHistory } from './history.svelte.js';
	import EntryList from './EntryList.svelte';

	let { originId, orderId }: { originId: number | null; orderId: number | null } = $props();
	const t = ru.pcDiagnostics;
	const history = createHistory(untrack(() => originId));
	const { list } = history;
	let picker = $state<HTMLInputElement>();
	let uploading = $state.raw<AbortController | null>(null);
	let problem = $state('');
	let expanded = $state(false);
	let tabs = $state<HTMLElement>();
	const section = $derived(orderId ? 'order' : 'workshop');
	const sections = $derived([
		{ value: 'order', label: t.thisOrder },
		{ value: 'workshop', label: t.workshop, count: inbox.count }
	]);
	const hasReports = $derived(!!(history.waiting.length || list.rows.length));
	const disabled = $derived(!!uploading);
	const loading = $derived(orderId ? list.loading : inbox.loading);
	const failed = $derived(orderId ? list.error && errorReason(list.error) : inbox.error);
	onDestroy(() => uploading?.abort());

	function select(value: string) {
		if (disabled || value === section) return;
		problem = '';
		expanded = false;
		inbox.showWorkshop(value === 'workshop');
	}
	async function openWorkshop() {
		select('workshop');
		await tick();
		tabs?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus();
	}
	function retry() {
		if (orderId) history.reload();
		void inbox.refresh(false);
	}
	async function upload() {
		const file = picker?.files?.[0];
		if (!file || !picker || uploading) return;
		picker.value = '';
		problem = fileProblem(file) ?? '';
		if (problem) return;
		const controller = (uploading = new AbortController());
		const { signal } = controller;
		try {
			const row = await importDiagnostic(file, orderId, signal);
			if (signal.aborted) return;
			void inbox.refresh(false);
			if (row.state === 'rejected') {
				problem =
					'Эту редакцию уже отклонили. Для повторной отправки сохраните новую редакцию в диагностике.';
			} else {
				inbox.openReport(row.id, row.state === 'pending');
			}
		} catch (e) {
			if (!signal.aborted && !lostAccess(e)) problem = errorReason(e);
		} finally {
			if (!signal.aborted) uploading = null;
		}
	}
</script>

{#snippet uploadButton(primary = true)}
	<Button
		variant={primary ? 'primary' : 'secondary'}
		icon={FileUp}
		busy={disabled}
		onclick={() => picker?.click()}>{t.upload}</Button
	>
{/snippet}

{#snippet compactKit()}
	<Disclosure title={t.checkPc} icon={Laptop} bind:expanded inset>
		{#if expanded}<Kit />{/if}
	</Disclosure>
{/snippet}

{#snippet feedback()}
	{#if inbox.exportResult}
		<Callout tone={inbox.exportResult.tone}>{inbox.exportResult.message}</Callout>
	{/if}
	{#if problem}<Callout tone="danger">{problem}</Callout>{/if}
	{#if failed}
		<Callout tone="danger"
			>{failed}
			{#snippet actions()}<Button size="sm" {disabled} onclick={retry}>{ru.common.retry}</Button
				>{/snippet}
		</Callout>
	{:else if loading && !(orderId ? hasReports : inbox.count !== undefined)}
		<div class="line" role="status"><Spinner size="sm" />{t.loadingReports}</div>
	{/if}
{/snippet}

{#snippet order()}
	<div class="stack">
		{@render feedback()}
		{#if hasReports}
			<EntryList rows={history.waiting} title={t.suggested} {disabled} />
			<EntryList rows={list.rows} title={t.accepted} {disabled} />
			{#if list.rows.length < list.total}
				<Button busy={list.loading} {disabled} onclick={() => list.loadMore()}>{t.loadMore}</Button>
			{/if}
			{@render compactKit()}
		{:else if !list.loading}
			<div class="steps">
				<section>
					<span class="number" aria-hidden="true">1</span>
					<div class="step">
						<h3>{t.checkPc}</h3>
						<Kit />
					</div>
				</section>
				<section>
					<span class="number" aria-hidden="true">2</span>
					<div class="step">
						<h3>{t.addResult}</h3>
						<p>{t.saveResult}</p>
						<div class="line">
							{@render uploadButton(false)}
							<Button variant="ghost" icon={InboxIcon} {disabled} onclick={openWorkshop}>
								{t.openWorkshop(inbox.count)}
							</Button>
						</div>
						{#if !failed}<p class="note">{t.historyEmpty}</p>{/if}
					</div>
				</section>
			</div>
		{/if}
	</div>
{/snippet}

{#snippet workshop()}
	<div class="stack">
		{#if !originId}
			<h3 class="line">
				{t.workshop}
				{#if inbox.count !== undefined}<span class="count num">{inbox.count}</span>{/if}
			</h3>
		{/if}
		<p>{t.workshopIntro}</p>
		{@render feedback()}
		{#if inbox.pending.length}
			<EntryList rows={inbox.pending} title={t.suggested} {disabled} />
		{:else if inbox.count === 0}
			<div class="empty">
				<EmptyState icon={InboxIcon} title={t.noReports} description={t.automatic}>
					{#snippet actions()}{@render uploadButton()}{/snippet}
				</EmptyState>
			</div>
		{/if}
		<p class="retention note"><Clock3 size={16} aria-hidden="true" />{t.retention}</p>
		{#if !originId}{@render compactKit()}{/if}
	</div>
{/snippet}

<Dialog
	bind:open={
		() => true,
		(v) => {
			if (!v && !uploading) inbox.close();
		}
	}
	title={originId ? t.forOrder(originId) : t.incoming}
	icon={MonitorCheck}
	size="lg"
	dismissible={!uploading}
>
	<input
		bind:this={picker}
		type="file"
		accept=".mwdiag"
		aria-label={t.pickFile}
		hidden
		onchange={upload}
	/>
	{#if originId}
		<div class="tabs" bind:this={tabs}>
			<Tabs items={sections} bind:value={() => section, select}>
				{#snippet content(value)}
					{#if value === section}
						{#if orderId}{@render order()}{:else}{@render workshop()}{/if}
					{/if}
				{/snippet}
			</Tabs>
		</div>
	{:else}
		{@render workshop()}
	{/if}
	{#snippet footer()}
		<div class="line foot">
			{#if orderId ? hasReports : inbox.count !== 0}
				{@render uploadButton()}
			{/if}
			<Button variant="ghost" icon={RefreshCw} busy={loading} {disabled} onclick={retry}
				>Обновить</Button
			>
			<div class="close"><Button {disabled} onclick={inbox.close}>{ru.common.close}</Button></div>
		</div>
	{/snippet}
</Dialog>

<style>
	:global(.mw-dialog.lg:not(.phone)):has(.foot) {
		width: min(45rem, 100% - 2 * var(--space-4));
	}
	.stack,
	.step {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.step {
		gap: var(--space-2);
	}
	.line {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.foot {
		width: 100%;
	}
	.close {
		margin-inline-start: auto;
	}
	h3,
	p {
		margin: 0;
	}
	h3 {
		font-size: var(--text-lg);
		font-weight: 600;
		line-height: var(--space-6);
	}
	p {
		color: var(--text-2);
	}
	.note {
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	.retention {
		display: flex;
		gap: var(--space-2);
		align-items: flex-start;
	}
	.retention :global(svg) {
		flex: none;
	}
	.empty {
		border-radius: var(--radius-md);
		background: var(--surface-2);
		border: 1px solid var(--border);
	}
	.empty :global(svg.lucide-inbox) {
		color: var(--accent-text);
	}
	.steps {
		padding-block: var(--space-1);
	}
	.steps section {
		position: relative;
		display: grid;
		grid-template-columns: auto minmax(0, 1fr);
		gap: var(--space-3);
		align-items: start;
	}
	.steps section:first-child {
		padding-bottom: var(--space-5);
	}
	.steps section:first-child::before {
		content: '';
		position: absolute;
		inset-block: calc(var(--space-6) + var(--space-1)) var(--space-1);
		inset-inline-start: var(--space-3);
		border-inline-start: 1px solid var(--border-strong);
	}
	.number,
	.count,
	.tabs :global(.mw-tab-count) {
		display: inline-grid;
		place-items: center;
		background: var(--accent-soft);
		color: var(--accent-text);
		font-size: var(--text-sm);
		font-weight: 600;
		border-radius: var(--radius-full);
	}
	.number {
		width: var(--space-6);
		height: var(--space-6);
		font-size: var(--text-md);
	}
	.count,
	.tabs :global(.mw-tab-count) {
		padding: 0 var(--space-1-5);
		line-height: var(--space-5);
	}
	.tabs :global(.mw-tabs-list) {
		overflow: visible;
	}
	.tabs :global(.mw-tab) {
		min-width: 0;
		white-space: normal;
		padding-block: var(--space-1);
		line-height: var(--leading-tight);
	}
	.tabs :global(.mw-tab:focus-visible) {
		outline-offset: -2px;
		border-radius: var(--radius-sm);
	}
	:global([data-width='xs']) .tabs :global(.mw-tab) {
		padding-inline: var(--space-2);
	}
	:global([data-width='xs']) .steps section {
		gap: var(--space-2);
	}
	:global([data-width='xs']) .line :global(.btn) {
		max-width: 100%;
		height: auto;
		min-height: var(--control-md);
		white-space: normal;
	}
	:global([data-width='xs']) .empty :global(.empty) {
		padding: var(--space-5) var(--space-1);
	}
	:global([data-width='xs']) .empty :global(.actions) {
		max-width: 100%;
	}
</style>
