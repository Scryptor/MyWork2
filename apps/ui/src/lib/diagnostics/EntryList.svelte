<script lang="ts">
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import type { DiagnosticEntry } from '$api/DiagnosticEntry';
	import { formatPrecise } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Badge from '#lib/ui/Badge.svelte';
	import { inbox } from './inbox.svelte.js';
	import { destination, reportTitle, serialLabel } from './format.js';

	let {
		rows,
		title,
		disabled = false
	}: { rows: DiagnosticEntry[]; title: string; disabled?: boolean } = $props();
	const t = ru.pcDiagnostics;
</script>

{#if rows.length}
	<section aria-label={title}>
		<h3>{title}</h3>
		<ul>
			{#each rows as { receipt: r, suggested_order_id: suggestion, latest_revision: latest } (r.id)}
				{@const s = r.summary}
				{@const waiting = r.state === 'pending'}
				{@const target = r.order_id ?? suggestion}
				<li>
					<button
						type="button"
						{disabled}
						aria-label="{t.reportNumber(r.id)} · {target
							? t.order(target)
							: destination(r.target)} · {reportTitle(r)} · {s?.model || t.modelMissing}"
						onclick={() => inbox.openReport(r.id, waiting)}
					>
						<span class="body">
							<span class="heading">
								<strong>{target ? t.order(target) : destination(r.target)}</strong>
								<Badge tone={waiting ? 'warning' : 'success'}
									>{waiting ? t.waiting : t.approved}</Badge
								>
								{#if latest > r.revision}<Badge tone="warning">{t.older(latest)}</Badge>{/if}
								{#if s?.demo}<Badge tone="info">{t.demo}</Badge>{/if}
								{#if s?.protected}<Badge tone="danger">{t.protected}</Badge>{/if}
							</span>
							<span>{reportTitle(r)}</span>
							<span><b>{s?.model || t.modelMissing}</b> · {serialLabel(s?.serial)}</span>
							<span class="meta"
								>{r.source === 'file' ? t.file : t.lan} · {formatPrecise(r.received_at)}</span
							>
							{#if r.decided_at}<span class="meta"
									>{t.decided(r.decided_by, formatPrecise(r.decided_at))}</span
								>{/if}
							{#if r.note}<span class="note">{r.note}</span>{/if}
						</span>
						<span class="action">
							{#if waiting}{t.verify}{/if}
							<ChevronRight size={16} aria-hidden="true" />
						</span>
					</button>
				</li>
			{/each}
		</ul>
	</section>
{/if}

<style>
	h3 {
		margin: 0 0 var(--space-1);
		font-size: var(--text-lg);
	}
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
	}
	li {
		border-top: 1px solid var(--border);
	}
	button {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		justify-content: space-between;
		width: 100%;
		padding: var(--space-3) var(--space-2);
		font: inherit;
		border: 0;
		background: transparent;
		color: var(--text);
		text-align: left;
		cursor: pointer;
		border-radius: var(--radius-sm);
	}
	button:disabled {
		cursor: wait;
		opacity: 0.65;
	}
	button:enabled:hover,
	button:focus-visible {
		background: var(--surface-2);
	}
	.body {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.heading {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	strong {
		color: var(--accent-text);
		font-size: var(--text-lg);
	}
	.meta {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.note {
		white-space: pre-wrap;
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.action {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		flex: none;
		color: var(--accent-text);
		font-weight: 500;
	}
</style>
