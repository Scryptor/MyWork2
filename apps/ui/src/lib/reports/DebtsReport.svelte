<script lang="ts">
	import type { DebtReport } from '$api/DebtReport';
	import { formatDate } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';

	let {
		report,
		clientId,
		onclient,
		onorder
	}: {
		report: DebtReport;
		clientId: number | undefined;
		onclient: (id: number) => void;
		onorder: (id: number, ids: number[]) => void;
	} = $props();

	const t = ru.reports;
	const selected = $derived(
		report.clients.find((c) => c.client_id === clientId) ?? report.clients[0]
	);
</script>

<h2>{t.debtsTitle}</h2>
<p>{t.debtsScope}</p>
{#if selected}
	{@const client = selected}
	<div class="columns">
		<Card padding="sm">
			<h3>{t.debtsTable}</h3>
			<div class="scroll">
				<table aria-label={t.debtsTable}>
					<thead>
						<tr><th scope="col">{ru.order.client}</th><th scope="col">{t.debt}</th></tr>
					</thead>
					<tbody>
						{#each report.clients as c (c.client_id)}
							<tr class:chosen={c.client_id === client.client_id}>
								<th scope="row">
									<button
										type="button"
										aria-pressed={c.client_id === client.client_id}
										onclick={() => onclient(c.client_id)}
									>
										{c.client_name} <span class="id">№ {c.client_id}</span>
									</button>
								</th>
								<td class="num">{formatMoney(c.total)}</td>
							</tr>
						{/each}
					</tbody>
					<tfoot>
						<tr><th scope="row">{t.total}</th><td class="num">{formatMoney(report.total)}</td></tr>
					</tfoot>
				</table>
			</div>
		</Card>
		<Card padding="sm">
			<h3>{client.client_name} <span class="id">№ {client.client_id}</span></h3>
			<div class="scroll">
				<table aria-label={client.client_name}>
					<thead>
						<tr>
							<th scope="col">{t.movesOrder}</th>
							<th scope="col">{t.issued}</th>
							<th scope="col">{ru.order.payments.remaining}</th>
						</tr>
					</thead>
					<tbody>
						{#each client.orders as order (order.id)}
							<tr>
								<th scope="row">
									<Button
										size="sm"
										onclick={() =>
											onorder(
												order.id,
												client.orders.map((o) => o.id)
											)}
									>
										{t.orderNumber(order.id)}
									</Button>
								</th>
								<td class="num">{order.issued_at ? formatDate(order.issued_at) : '—'}</td>
								<td class="num">{formatMoney(order.remaining)}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		</Card>
	</div>
{:else}
	<EmptyState title={t.debtsEmpty} />
{/if}

<style>
	h2,
	h3,
	p {
		margin: 0 0 var(--space-2);
		overflow-wrap: anywhere;
	}
	h2 {
		font-size: var(--text-xl);
	}
	h3 {
		font-size: var(--text-lg);
	}
	p,
	.id {
		color: var(--text-3);
		font-size: var(--text-sm);
		font-weight: 400;
	}
	.columns {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		align-items: start;
		gap: var(--space-4);
	}
	:global([data-width='xs']) .columns,
	:global([data-width='sm']) .columns {
		grid-template-columns: minmax(0, 1fr);
	}
	.scroll {
		overflow: auto;
		max-height: 55dvh;
	}
	table {
		width: 100%;
		border-collapse: collapse;
	}
	th,
	td {
		text-align: left;
		padding: var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.num,
	.id {
		white-space: nowrap;
	}
	th:last-child,
	td:last-child {
		text-align: right;
	}
	thead th,
	tfoot {
		position: sticky;
		background: var(--surface-2);
	}
	thead th {
		top: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
		font-weight: 500;
	}
	tfoot {
		bottom: 0;
		font-weight: 600;
	}
	.chosen {
		background: var(--accent-soft);
	}
	button {
		width: 100%;
		min-height: var(--control-md);
		padding: 0;
		border: 0;
		background: transparent;
		text-align: left;
		font: inherit;
		font-weight: 500;
		color: var(--accent-text);
		overflow-wrap: anywhere;
		cursor: pointer;
	}
	button:hover {
		text-decoration: underline;
	}
</style>
