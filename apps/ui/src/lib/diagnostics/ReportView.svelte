<script lang="ts">
	import Download from '@lucide/svelte/icons/download';
	import ListFilter from '@lucide/svelte/icons/list-filter';
	import Rows from './Rows.svelte';
	import type { DiagnosticView } from '$api/DiagnosticView';
	import type { DiagnosticReceipt } from '$api/DiagnosticReceipt';
	import { compareDiagnostics, diagnosticOriginal } from '#lib/api/diagnostics.js';
	import { errorReason } from '#lib/api/client.js';
	import { lostAccess } from './inbox.svelte.js';
	import { downloadBlob } from '#lib/platform/download.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { elapsed } from './chart.js';
	import { reportTitle, serialLabel } from './format.js';
	import Measurements from './Measurements.svelte';
	import Details from './Details.svelte';
	import Read from './Read.svelte';
	import Comparison from './Comparison.svelte';

	let {
		report,
		orderId,
		accepted
	}: { report: DiagnosticView; orderId: number | null; accepted: DiagnosticReceipt[] } = $props();
	const t = ru.pcDiagnostics;
	const receipt = $derived(report.receipt);
	const summary = $derived(receipt.summary);
	const highlights = $derived(
		report.highlights.filter((row) => row.label !== 'Прогон' || row.value !== report.run)
	);
	const options = $derived(
		accepted
			.filter(
				(r) =>
					r.id !== receipt.id &&
					r.state === 'accepted' &&
					r.order_id === orderId &&
					orderId !== null
			)
			.map((r) => ({ value: r.id, label: reportTitle(r) }))
	);
	const items = $derived([{ value: 0, label: t.noComparison }, ...options]);
	let choice = $state<{ report: number; order: number | null; before: number } | null>(null);
	const before = $derived(
		choice &&
			choice.report === receipt.id &&
			choice.order === orderId &&
			options.some((o) => o.value === choice?.before)
			? choice.before
			: 0
	);
	const choose = (value: number | null) =>
		(choice = { report: receipt.id, order: orderId, before: value ?? 0 });
	const metrics = $derived(
		report.channels.map((after) => ({ after, before: null, delta: null, reason: null }))
	);
	let download = $state<AbortController | null>(null);
	let problem = $state('');

	$effect(() => {
		void receipt.id;
		problem = '';
		download = null;
		return () => download?.abort();
	});
	async function save() {
		if (download) return;
		problem = '';
		const controller = (download = new AbortController());
		const id = receipt.id;
		try {
			const file = await diagnosticOriginal(id, controller.signal);
			if (!controller.signal.aborted)
				downloadBlob(file.filename ?? `Диагностика-${id}.mwdiag`, file.blob);
		} catch (e) {
			if (!controller.signal.aborted && !lostAccess(e)) problem = errorReason(e);
		} finally {
			if (download === controller) download = null;
		}
	}
</script>

<section class="report" aria-label="Результаты диагностики">
	<header>
		<div class="identity">
			<h3>{summary?.model || t.modelMissing}</h3>
			<span>{serialLabel(summary?.serial)}</span>
		</div>
		<Button icon={Download} busy={download !== null} size="sm" onclick={save}>{t.original}</Button>
	</header>
	{#if problem}<Callout tone="danger">{problem}</Callout>{/if}
	<div class="title">{reportTitle(receipt)}</div>
	{#if summary}
		<div class="badges">
			{#if summary.demo}<Badge tone="info">{t.demo}</Badge>{/if}
			{#if summary.protected}<Badge tone="danger">{t.protected}</Badge>{/if}
			{#if !summary.full}<Badge tone="neutral">{t.partial}</Badge>{/if}
			<span>{t.progress[summary.progress]} · {elapsed(report.elapsed_ms)}</span>
		</div>
	{/if}
	{#if report.note}<div class="note">{report.note}</div>{/if}
	<div class="findings">
		<div>
			<span>Прогон</span><strong data-tone={summary?.protected ? 'problem' : 'neutral'}
				>{report.run}</strong
			>
		</div>
		{#each highlights.slice(0, 4) as line, i (i)}
			<div><span>{line.label}</span><strong data-tone={line.tone}>{line.value}</strong></div>
		{/each}
	</div>
	<Rows
		title="Остальные замечания"
		icon={ListFilter}
		rows={highlights.slice(4)}
		search={(line) => line.label + ' ' + line.value}
	>
		{#snippet children(line)}<div>
				<span>{line.label}</span> · <strong data-tone={line.tone}>{line.value}</strong>
			</div>{/snippet}
	</Rows>
	{#if options.length}
		<Select label={t.compare} {items} bind:value={() => before, choose} />
	{/if}
	{#if before && orderId !== null}
		{@const target = orderId}
		{#key before}
			<Read load={(signal) => compareDiagnostics(before, receipt.id, target, signal)}>
				{#snippet children(comparison)}
					<Comparison {comparison} />
				{/snippet}
			</Read>
		{/key}
	{:else if report.channels.length}
		{#key receipt.id}<Measurements {metrics} afterId={receipt.id} />{/key}
	{/if}
	{#key receipt.id}<Details {report} />{/key}
</section>

<style>
	.report {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		min-width: 0;
		color: var(--text);
		font-size: var(--text-md);
		line-height: var(--leading-normal);
		overflow-wrap: anywhere;
	}
	header,
	.badges {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	header {
		justify-content: space-between;
	}
	h3 {
		margin: 0;
		font-size: var(--text-xl);
		line-height: var(--leading-tight);
	}
	.title,
	.identity span {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.title {
		font-weight: 500;
	}
	.badges,
	.findings {
		font-variant-numeric: tabular-nums;
	}
	.note {
		white-space: pre-wrap;
		padding-left: var(--space-3);
		border-left: 3px solid var(--border-strong);
	}
	.findings {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-1);
		padding: var(--space-2) var(--space-3);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.findings > div {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-1) var(--space-4);
		flex-wrap: wrap;
	}
	.findings span,
	.report :global([data-tone='muted']) {
		color: var(--text-2);
	}
	.findings strong {
		font-weight: 500;
	}
	.report :global([data-tone='problem']) {
		color: var(--danger-text);
	}
	.report :global([data-tone='warning']) {
		color: var(--warning-text);
	}
	.report :global([data-tone='info']) {
		color: var(--info-text);
	}
	.report :global([data-tone='good']) {
		color: var(--success-text);
	}
	.report :global(.sections > section) {
		border-top: 1px solid var(--border);
	}
</style>
