<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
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
	import { inbox, openDiagnostics, lostAccess } from './inbox.svelte.js';
	import { fileProblem } from './review.js';
	import { createHistory } from './history.svelte.js';
	import EntryList from './EntryList.svelte';

	let { orderId }: { orderId: number | null } = $props();
	const t = ru.pcDiagnostics;
	const history = createHistory(untrack(() => orderId));
	const { list } = history;
	let picker = $state<HTMLInputElement>();
	let uploading = $state.raw<AbortController | null>(null);
	let problem = $state('');
	const loading = $derived(orderId ? list.loading : inbox.loading);
	const failed = $derived(orderId ? list.error && errorReason(list.error) : inbox.error);
	onDestroy(() => uploading?.abort());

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

<Dialog
	bind:open={
		() => true,
		(v) => {
			if (!v && !uploading) inbox.close();
		}
	}
	title={orderId ? t.forOrder(orderId) : t.incoming}
	icon={MonitorCheck}
	size="lg"
	dismissible={!uploading}
>
	<div class="content">
		<div class="tools">
			<input
				bind:this={picker}
				type="file"
				accept=".mwdiag"
				aria-label={t.pickFile}
				hidden
				onchange={upload}
			/>
			<Button
				variant="primary"
				icon={FileUp}
				busy={uploading !== null}
				onclick={() => picker?.click()}>{t.upload}</Button
			>
			<Button
				variant="ghost"
				icon={RefreshCw}
				busy={loading}
				disabled={uploading !== null}
				onclick={retry}>Обновить</Button
			>
		</div>
		{#if problem}<Callout tone="danger">{problem}</Callout>{/if}
		{#if failed}
			<Callout tone="danger"
				>{failed}
				{#snippet actions()}<Button size="sm" disabled={!!uploading} onclick={retry}
						>{ru.common.retry}</Button
					>{/snippet}
			</Callout>
		{/if}
		{#if orderId}
			<EntryList rows={history.waiting} title={t.suggested} disabled={!!uploading} />
			<EntryList rows={list.rows} title={t.accepted} disabled={!!uploading} />
			{#if !list.rows.length && !list.loading && !failed}<p>{t.historyEmpty}</p>{/if}
			{#if list.rows.length < list.total}
				<Button busy={list.loading} disabled={!!uploading} onclick={() => list.loadMore()}
					>{t.loadMore}</Button
				>
			{/if}
		{:else}
			<EntryList rows={inbox.pending} title={t.suggested} disabled={!!uploading} />
			{#if !inbox.pending.length && !loading && !failed}<p>{t.noReports}</p>{/if}
		{/if}
		{#if loading && !failed}<Spinner size="sm" />{/if}
	</div>
	{#snippet footer()}
		<div class="foot">
			{#if orderId}<Button variant="ghost" disabled={!!uploading} onclick={() => openDiagnostics()}
					>{t.incoming}</Button
				>
			{:else}<span>Отчёты ждут решения 14 дней.</span>{/if}
			<Button disabled={!!uploading} onclick={inbox.close}>{ru.common.close}</Button>
		</div>
	{/snippet}
</Dialog>

<style>
	.content {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		font-size: var(--text-md);
	}
	.tools,
	.foot {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.foot {
		width: 100%;
		justify-content: space-between;
	}
	.foot span,
	p {
		color: var(--text-2);
		margin: 0;
	}
	.foot span {
		font-size: var(--text-sm);
	}
</style>
