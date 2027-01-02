<script lang="ts">
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { reportMenu } from '#lib/context-menu/reports.js';
	import { tick, untrack } from 'svelte';
	import type { OrderReportDetails } from '$api/OrderReportDetails';
	import type { OrderReportQuery } from '$api/OrderReportQuery';
	import type { ReportTotals } from '$api/ReportTotals';
	import { errorReason } from '#lib/api/client.js';
	import { orderReportDetails } from '#lib/api/reports.js';
	import { formatPrecise } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import SlideOver from '#lib/ui/SlideOver.svelte';

	let {
		title,
		query,
		open,
		revision = 0,
		showOrderPay = true,
		onloaded,
		onclose,
		onorder
	}: {
		title: string;
		query: OrderReportQuery;
		open: boolean;
		revision?: number;
		showOrderPay?: boolean;
		onloaded?: (totals: ReportTotals) => void;
		onclose: () => void;
		onorder: (id: number, ids: number[]) => void;
	} = $props();

	const t = ru.reports;
	const id = $props.id();
	const pageSize = 50;
	const requestKey = $derived(open ? JSON.stringify(query) : null);
	let details = $state.raw<OrderReportDetails | null>(null);
	let error = $state<string | null>(null);
	let retries = $state(0);
	let visibleCount = $state(pageSize);
	let previousKey: string | null = null;
	const ids = $derived(details?.rows.map((row) => row.id) ?? []);

	async function showMore() {
		const firstNew = details?.rows[visibleCount];
		visibleCount += pageSize;
		await tick();
		if (firstNew) document.getElementById(`${id}-row-${firstNew.id}`)?.focus();
	}

	async function load(selected: OrderReportQuery, signal: AbortSignal) {
		error = null;
		try {
			const result = await orderReportDetails(selected, signal);
			if (signal.aborted) return;
			details = result;
			onloaded?.(result.totals);
		} catch (cause) {
			if (!signal.aborted) error = errorReason(cause);
		}
	}

	$effect(() => {
		if (requestKey !== previousKey) {
			details = null;
			visibleCount = pageSize;
		}
		previousKey = requestKey;
		if (!requestKey) return;
		void revision;
		void retries;
		const controller = new AbortController();
		untrack(() => void load(query, controller.signal));
		return () => controller.abort();
	});
</script>

{#snippet money(label: string, value: number)}
	<span class="money"
		><span class="label">{label}</span>
		<span class="num" data-menu-column="amount">{formatMoney(value)}</span></span
	>
{/snippet}

{#snippet sums(
	values: Pick<
		ReportTotals,
		'revenue' | 'costs' | 'profit' | 'waiver' | 'buyout' | 'master_pay' | 'workshop'
	>,
	percent?: number | null
)}
	<span class="sums">
		{@render money(t.revenue, values.revenue)}
		{@render money(t.costs, values.costs)}
		{@render money(t.profit, values.profit)}
		{#if showOrderPay && values.master_pay !== undefined}
			{@render money(
				percent === undefined ? t.masterPay : t.masterLine(percent),
				values.master_pay
			)}
			{@render money(t.workshop, values.workshop ?? values.profit - values.master_pay)}
		{/if}
		{#if values.waiver}{@render money(ru.settlement.waiver, values.waiver)}{/if}
		{#if values.buyout}{@render money(ru.settlement.payout, values.buyout)}{/if}
	</span>
{/snippet}

{#snippet field(label: string, value: string)}
	<span class="field"
		><span class="label">{label}</span> <span data-menu-column="value">{value}</span></span
	>
{/snippet}

<SlideOver {open} {title} {onclose}>
	{#snippet header()}
		{#if details && !error}
			<span class="count">{countLabel(details.totals.orders, ru.orders.forms)}</span>
			{@render sums(details.totals)}
		{/if}
	{/snippet}
	{#if error}
		<p role="alert">{t.detailsFailed} {error}</p>
		<Button onclick={() => retries++}>{ru.common.retry}</Button>
	{:else if !details}
		<p role="status">{ru.common.loading}</p>
	{:else if !details.rows.length}
		<p>{t.empty}</p>
	{:else}
		<ul aria-label={t.issuedOrders}>
			{#each details.rows.slice(0, visibleCount) as row (row.id)}
				<li>
					<button
						class="order"
						use:rowMenu={(target) =>
							reportMenu(target, { order: { run: () => onorder(row.id, ids) } })}
						id="{id}-row-{row.id}"
						type="button"
						aria-labelledby="{id}-order-{row.id}"
						aria-describedby="{id}-details-{row.id}"
						onclick={(event) => {
							event.currentTarget.focus({ preventScroll: true });
							onorder(row.id, ids);
						}}
					>
						<span class="identity" id="{id}-order-{row.id}">
							<strong class="number num" data-menu-column="order">{t.orderNumber(row.id)}</strong>
							<span data-menu-column="device">{row.device}</span>
						</span>
						<span class="details" id="{id}-details-{row.id}">
							{#if row.issued_at}{@render field(
									ru.orders.issuedAt,
									formatPrecise(row.issued_at)
								)}{/if}
							{#if row.client_name}{@render field(ru.order.client, row.client_name)}{/if}
							{#if row.master}{@render field(ru.order.master, row.master)}{/if}
							{#if row.related_order_id}
								{@render field(
									row.warranty_state ? ru.devices[row.warranty_state] : ru.devices.repeated,
									ru.devices.source(row.related_order_id)
								)}
							{/if}
							{#if row.work_done}{@render field(ru.order.workDone, row.work_done)}{/if}
							{#if row.urgency_fee}{@render field(
									ru.order.urgency,
									formatMoney(row.urgency_fee)
								)}{/if}
							{#if row.discount}{@render field(ru.order.discount, formatMoney(row.discount))}{/if}
							{@render sums(row, row.master_percent)}
						</span>
					</button>
				</li>
			{/each}
		</ul>
		{#if details.rows.length > visibleCount}
			<Button onclick={showMore}>{t.moreOrders}</Button>
		{/if}
	{/if}
</SlideOver>

<style>
	.count,
	.label {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.sums {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-2);
	}
	.money {
		display: grid;
		gap: var(--space-0-5);
		overflow-wrap: anywhere;
	}
	.money .num {
		font-weight: 600;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li + li {
		border-top: 1px solid var(--border);
	}
	.order {
		display: grid;
		gap: var(--space-2);
		width: 100%;
		padding: var(--space-3) var(--space-2);
		border: 0;
		border-radius: var(--radius-sm);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.order:hover,
	.order:focus-visible {
		background: var(--surface-2);
	}
	.identity {
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.number {
		margin-inline-end: var(--space-2);
		color: var(--accent-text);
	}
	.details {
		display: grid;
		gap: var(--space-1);
	}
	.field {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 2fr);
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.field > :last-child {
		white-space: pre-line;
	}
	.details .sums {
		margin-top: var(--space-1);
	}
</style>
