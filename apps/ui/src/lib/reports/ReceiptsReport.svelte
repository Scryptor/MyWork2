<script lang="ts">
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { reportMenu } from '#lib/context-menu/reports.js';
	import type { ReceiptsReport } from '$api/ReceiptsReport';
	import type { ReceiptTotals } from '$api/ReceiptTotals';
	import { formatDate } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Card from '#lib/ui/Card.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';

	let { report }: { report: ReceiptsReport } = $props();
	const t = ru.reports;
	const payments = ru.order.payments;
	const methods = ['cash', 'card', 'transfer', 'unknown'] as const;
</script>

{#snippet sums(totals: ReceiptTotals)}
	{#each methods as method (method)}
		<td>{formatMoney(totals[method])}</td>
	{/each}
	<td><strong>{formatMoney(totals.total)}</strong></td>
{/snippet}

<h2>{t.receiptsTitle}</h2>
<p>{t.receiptsScope}</p>
{#if report.days.length}
	<Card padding="sm">
		<div class="scroll">
			<table class="num" aria-label={t.receiptsTitle}>
				<thead>
					<tr>
						<th scope="col">{payments.day}</th>
						{#each methods as method (method)}
							<th scope="col">{payments.methods[method]}</th>
						{/each}
						<th scope="col">{t.receiptsTotal}</th>
					</tr>
				</thead>
				<tbody>
					{#each report.days as row (row.day)}
						<tr tabindex="0" use:rowMenu={(target) => reportMenu(target)}>
							<th scope="row">{formatDate(row.day)}</th>
							{@render sums(row.totals)}
						</tr>
					{/each}
				</tbody>
				<tfoot>
					<tr tabindex="0" use:rowMenu={(target) => reportMenu(target)}>
						<th scope="row">{t.receiptsTotal}</th>{@render sums(report.totals)}
					</tr>
				</tfoot>
			</table>
		</div>
	</Card>
{:else}
	<EmptyState title={t.receiptsEmpty} />
{/if}

<style>
	h2 {
		margin: 0;
		font-size: var(--text-lg);
	}
	p {
		color: var(--text-2);
		margin: var(--space-1) 0 var(--space-4);
	}
	.scroll {
		overflow-x: auto;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		white-space: nowrap;
	}
	td,
	th {
		padding: var(--space-3);
		text-align: right;
		border-bottom: 1px solid var(--border);
	}
	th:first-child {
		text-align: left;
		position: sticky;
		left: 0;
		background: var(--surface);
	}
	thead {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	tfoot {
		font-weight: 600;
	}
</style>
