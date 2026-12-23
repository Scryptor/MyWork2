<script lang="ts">
	import { untrack } from 'svelte';
	import type { DiagnosticView } from '$api/DiagnosticView';
	import { errorReason } from '#lib/api/client.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { createHistory } from './history.svelte.js';
	import ReportView from './ReportView.svelte';

	let { report, orderId }: { report: DiagnosticView; orderId: number | null } = $props();
	const history = createHistory(untrack(() => orderId));
	const { list } = history;
	const accepted = $derived(list.rows.map((row) => row.receipt));
</script>

{#if list.error}
	<Callout tone="warning" title="Не удалось обновить отчёты для сравнения">
		{errorReason(list.error)}
		{#snippet actions()}<Button size="sm" onclick={history.reload}>{ru.common.retry}</Button
			>{/snippet}
	</Callout>
{/if}
{#if list.rows.length < list.total}
	<div>
		<Button size="sm" busy={list.loading} onclick={() => list.loadMore()}
			>Ещё отчёты для сравнения</Button
		>
	</div>
{/if}
<ReportView {report} {orderId} {accepted} />
