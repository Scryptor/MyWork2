<script lang="ts">
	import type { DiagnosticMetric } from '$api/DiagnosticMetric';
	import type { DiagnosticChannel } from '$api/DiagnosticChannel';
	import { diagnosticSeries } from '#lib/api/diagnostics.js';
	import { ru } from '#lib/i18n/ru.js';
	import Select from '#lib/ui/Select.svelte';
	import Chart from './Chart.svelte';
	import Read from './Read.svelte';
	import Slice from './Slice.svelte';
	import { channelName, reading } from './chart.js';

	let {
		metrics,
		beforeId = null,
		afterId
	}: { metrics: DiagnosticMetric[]; beforeId?: number | null; afterId: number } = $props();
	const t = ru.pcDiagnostics;
	const comparing = $derived(beforeId !== null);
	const channel = (m: DiagnosticMetric) => m.after ?? m.before;
	const distinct = (a: DiagnosticChannel, b: DiagnosticChannel) =>
		a.metric !== b.metric || a.unit !== b.unit || channelName(a) !== channelName(b);
	const title = (m: DiagnosticMetric) => {
		if (m.before && m.after && distinct(m.before, m.after))
			return channelName(m.before) + ' → ' + channelName(m.after);
		const c = channel(m);
		return c ? channelName(c) : '—';
	};
	const peak = (c: DiagnosticChannel | null) => (c ? reading(c.max, c.unit) : '—');
	const options = $derived(metrics.map((m, i) => ({ value: i, label: title(m) })));
	const first = $derived(metrics.findIndex((m) => channel(m)?.unit === '°C' && channel(m)?.valid));
	let selected = $state<number | null>(null);
	const current = $derived(selected ?? Math.max(0, first));
	const metric = $derived(metrics[current]);

	const load = (signal: AbortSignal) =>
		Promise.all([
			beforeId !== null && metric?.before
				? diagnosticSeries(beforeId, metric.before.index, signal)
				: null,
			metric?.after ? diagnosticSeries(afterId, metric.after.index, signal) : null
		]);
</script>

{#if metric}
	<section aria-label={t.measurements}>
		{#if options.length > 1}
			<Select
				label={t.measurements}
				items={options}
				bind:value={() => current, (value) => (selected = value)}
			/>
		{:else}
			<h4>{title(metric)}</h4>
		{/if}
		{#key current}
			{#if metric.reason}<div class="reason">{metric.reason}</div>{/if}
			<Read {load}>
				{#snippet children([before, after])}
					{#if before && after && (before.channel.metric !== after.channel.metric || before.channel.unit !== after.channel.unit)}
						<Chart {before} describe />
						<Chart {after} describe />
					{:else}
						<Chart
							{before}
							{after}
							describe={!!before && !!after && distinct(before.channel, after.channel)}
						/>
					{/if}
				{/snippet}
			</Read>
		{/key}
		{#if comparing}
			<div class="peaks">
				<h4>Пиковые значения</h4>
				<div class="row heading" aria-hidden="true">
					<span>Датчик</span><span>{t.before}</span><span>{t.after}</span><span>Разница</span>
				</div>
				<Slice rows={metrics} search={title}>
					{#snippet children(m)}
						{@const c = channel(m)}
						<div class="row num">
							<button
								type="button"
								class:selected={m === metric}
								aria-pressed={m === metric}
								onclick={() => (selected = metrics.indexOf(m))}
							>
								{#if m.before && m.after && distinct(m.before, m.after)}
									{m.before.label} → {m.after.label}
									<small>{t.before} · {m.before.device} · {m.before.source}</small>
									<small>{t.after} · {m.after.device} · {m.after.source}</small>
								{:else}
									{c?.label ?? '—'}<small>{c?.device}</small>
								{/if}
							</button>
							<span><small>{t.before}</small>{peak(m.before)}</span>
							<span><small>{t.after}</small>{peak(m.after)}</span>
							<span
								><small>Разница</small><strong>{reading(m.delta, c?.unit ?? '', true)}</strong
								></span
							>
						</div>
						{#if m.reason}<div class="reason">{m.reason}</div>{/if}
					{/snippet}
				</Slice>
				<p>Разница рассчитана по исходным значениям. Из текущего пика вычтен исходный.</p>
			</div>
		{/if}
	</section>
{/if}

<style>
	section {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
	}
	h4,
	p {
		margin: 0;
		overflow-wrap: anywhere;
	}
	h4 {
		font-size: var(--text-lg);
	}
	p,
	.heading,
	small,
	.reason {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.reason {
		margin-top: var(--space-1);
		color: var(--warning-text);
	}
	.peaks {
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1.8fr) repeat(3, minmax(0, 1fr));
		align-items: center;
		gap: var(--space-2);
		text-align: right;
	}
	.heading {
		padding-block: var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.heading span:first-child {
		text-align: left;
	}
	button {
		background: transparent;
		text-align: left;
		cursor: pointer;
		padding: 0;
		border: 0;
		color: var(--text);
		font: inherit;
		font-weight: 500;
		overflow-wrap: anywhere;
	}
	button:hover,
	button.selected {
		color: var(--accent-text);
		text-decoration: underline;
		text-underline-offset: var(--space-0-5);
	}
	small {
		display: block;
		font-weight: 400;
	}
	.row span small {
		display: none;
	}
	:global([data-width='xs']) .row {
		grid-template-columns: repeat(3, minmax(0, 1fr));
		text-align: left;
	}
	:global([data-width='xs']) button {
		grid-column: 1/-1;
	}
	:global([data-width='xs']) .row span small {
		display: block;
	}
	:global([data-width='xs']) .heading {
		display: none;
	}
</style>
