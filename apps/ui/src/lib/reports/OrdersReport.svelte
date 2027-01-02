<script lang="ts">
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { reportMenu } from '#lib/context-menu/reports.js';
	import type { OrderReportQuery } from '$api/OrderReportQuery';
	import OrderFinance from './OrderFinance.svelte';
	import { hasShares } from './finance.js';
	import type { OrderReport } from '$api/OrderReport';
	import type { ReportGroupBy } from '$api/ReportGroupBy';
	import type { ReportTotals } from '$api/ReportTotals';
	import { formatDayMonth, formatMonthYear } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Chart from '#lib/ui/Chart.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';

	let {
		report: saved,
		query = {},
		today = '',
		canCash = false,
		onclearfilters,
		oneditstate,
		onreload,
		onshares,
		groupBy,
		groupChoice,
		selectedPoint,
		onpointselect,
		ongroupchange
	}: {
		report: OrderReport;
		query?: OrderReportQuery;
		today?: string;
		canCash?: boolean;
		onclearfilters?: () => void;
		oneditstate?: (dirty: boolean, saving: boolean) => void;
		onreload?: (saved?: OrderReport) => void;
		onshares?: (shares: boolean) => void;
		groupBy: ReportGroupBy;
		groupChoice?: ReportGroupBy;
		selectedPoint?: number;
		onpointselect?: (index: number) => void;
		ongroupchange: (by: ReportGroupBy) => void;
	} = $props();

	let preview = $state.raw<OrderReport | null>(null);
	const report = $derived(preview ?? saved);
	const shares = $derived(hasShares(report.finance));
	const multiple = $derived((report.finance?.periods.length ?? 0) > 1);
	const partial = $derived(
		query.master_user_id !== undefined || query.device_type || query.brand || query.source
	);
	$effect(() => onshares?.(shares));
	const t = ru.reports;
	const groupColumns: Record<ReportGroupBy, string> = {
		master: t.master,
		service_point: t.point,
		device_type: t.deviceType,
		brand: t.brand,
		source: t.source
	};
	const groupOptions = (Object.keys(groupColumns) as ReportGroupBy[]).map((value) => ({
		value,
		label: t.comparisonGroups[value]
	}));
	const totals = $derived(report.totals);
	const average = $derived(totals.orders > 0 ? Math.round(totals.profit / totals.orders) : 0);
	const highestRevenue = $derived(
		report.groups.reduce((highest, group) => Math.max(highest, group.totals.revenue), 0)
	);
	const timeTitle = $derived(report.step === 'month' ? t.monthlyTimeline : t.dailyTimeline);
	const timeLabel = $derived(report.step === 'month' ? formatMonthYear : formatDayMonth);
	const timeCategories = $derived(report.timeline.map((point) => timeLabel(point.start)));
	const timeline = $derived({
		revenue: { name: t.revenue, values: report.timeline.map((p) => p.totals.revenue) },
		profit: { name: t.profit, values: report.timeline.map((p) => p.totals.profit) },
		costs: { name: t.costs, values: report.timeline.map((p) => p.totals.costs) }
	});
	const id = $props.id();
</script>

<div class="report">
	<section class="summary" aria-label={t.issuedOrders}>
		<div class="intro">
			<h2>{t.issuedOrders}</h2>
			<span class="count" role="group" aria-label={t.ordersTile}
				><strong class="num">{totals.orders}</strong>
				<span>{t.withoutRepair(totals.without_repair)}</span>
				<HelpHint title={t.ordersTile} text={t.ordersHint} /></span
			>
		</div>
		<div role="group" aria-label={t.tiles}>
			<dl class="metrics">
				{@render metric(
					t.revenue,
					formatMoney(totals.revenue),
					t.discounts(formatMoney(totals.discounts)),
					'revenue'
				)}
				{@render metric(t.costs, formatMoney(totals.costs), t.costsHint, 'costs')}
				{@render metric(
					t.profit,
					formatMoney(totals.profit),
					t.profitAverage(formatMoney(average)),
					'profit',
					t.profitHelp
				)}
				{#if shares && report.finance}
					{@render metric(
						t.finance.expenses,
						formatMoney(report.finance.expenses),
						t.finance.expenseHint,
						'expenses'
					)}
					{#if multiple}
						{@render metric(
							t.finance.totalPaid,
							formatMoney(report.finance.paid),
							t.finance.periods,
							'paid'
						)}
					{:else}
						{@render metric(
							t.finance.net,
							formatMoney(Math.max(0, report.finance.periods[0]!.after_expenses)),
							t.finance.netHint,
							'net'
						)}
					{/if}
				{:else}
					{@render metric(
						t.masterPay,
						formatMoney(totals.master_pay),
						report.master_percents ? t.masterPayHint(report.master_percents) : '',
						'master_pay'
					)}
					{@render metric(
						t.workshop,
						formatMoney(totals.workshop ?? totals.profit - totals.master_pay),
						t.workshopHint,
						'workshop',
						t.workshopHelp
					)}
				{/if}
			</dl>
			{#if totals.waiver || totals.buyout}
				<dl class="agreements">
					{#if totals.waiver}{@render metric(
							t.waivers,
							formatMoney(totals.waiver),
							t.waiversHint,
							'waiver'
						)}{/if}
					{#if totals.buyout}{@render metric(
							ru.settlement.payout,
							formatMoney(totals.buyout),
							t.buyoutHint,
							'buyout'
						)}{/if}
				</dl>
			{/if}
		</div>
	</section>

	{#if saved.finance}
		<OrderFinance
			finance={saved.finance}
			{query}
			{today}
			{oneditstate}
			{onreload}
			onpreview={(next) => {
				preview = next;
			}}
		/>
	{:else if canCash && partial}
		<div class="partial">
			<span>{t.finance.partial}</span>
			<button type="button" onclick={onclearfilters}>{t.finance.clear}</button>
		</div>
	{/if}

	{#if totals.warranty_cases || totals.repeat_defects}
		<section class="summary" aria-label="Повторные обращения">
			<h2>Повторные обращения</h2>
			<dl class="agreements">
				{@render metric(
					'Повтор неисправности',
					String(totals.repeat_defects),
					'без проверки гарантии',
					'repeat_defects'
				)}
				{#if totals.warranty_cases}
					{@render metric(
						'Проверок гарантии',
						String(totals.warranty_cases),
						`Подтверждено — ${totals.warranty_covered} · Отклонено — ${totals.warranty_rejected} · Дефект не выявлен — ${totals.warranty_no_fault}`,
						'warranty_cases'
					)}
					{@render metric(
						'Затраты по гарантии',
						formatMoney(totals.warranty_costs),
						'уже включены в затраты',
						'warranty_costs'
					)}
					{@render metric(
						'Платные допработы',
						formatMoney(totals.warranty_extras),
						'уже включены в выручку',
						'warranty_extras'
					)}
				{/if}
			</dl>
		</section>
	{/if}
	{#if totals.orders === 0}
		<EmptyState title={t.empty} />
	{:else}
		{#if timeCategories.length}
			<section class="timeline" aria-label={timeTitle}>
				<Chart
					label={timeTitle}
					categories={timeCategories}
					reportTimeline={timeline}
					selectablePoints={report.timeline.map((point) => point.totals.orders > 0)}
					{selectedPoint}
					{onpointselect}
					format={formatMoney}
					height={216}
				/>
			</section>
		{/if}
		<section class="comparison" aria-labelledby="{id}-comparison">
			<div class="comparison-head">
				<h2 id="{id}-comparison">{t.comparison}</h2>
				<SegmentedControl
					label={t.groupBy}
					options={groupOptions}
					bind:value={() => groupChoice ?? groupBy, ongroupchange}
				/>
			</div>
			<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
			<div class="scroll" role="region" aria-label={t.groupsRegion} tabindex="0">
				<table aria-label={t.groupsTable}>
					<thead>
						<tr>
							<th scope="col" class="text">{groupColumns[groupBy]}</th>
							<th scope="col">{t.columnOrders}</th>
							<th scope="col">{t.columnWithoutRepair}</th>
							<th scope="col" class="revenue-cell">{t.columnRevenue}</th>
							<th scope="col">{t.columnCosts}</th>
							<th scope="col">{t.columnProfit}</th>
							{#if !shares}
								<th scope="col">{t.columnMasterPay}</th>
								<th scope="col">{t.workshop}</th>
							{/if}
							{#if totals.waiver}<th scope="col">{t.waivers}</th>{/if}
							{#if totals.buyout}<th scope="col">{ru.settlement.payout}</th>{/if}
						</tr>
					</thead>
					<tbody>
						{#each report.groups as group (group.key)}
							{@render line(group.label, group.totals, true)}
						{/each}
					</tbody>
					<tfoot>
						{@render line(t.total, totals, false)}
					</tfoot>
				</table>
			</div>
		</section>
	{/if}
</div>

{#snippet metric(
	label: string,
	value: string,
	hint: string,
	key: keyof ReportTotals | 'expenses' | 'paid' | 'net',
	help?: string
)}
	<div class="metric" role="group" aria-labelledby="{id}-metric-{key}">
		<dt>
			<span id="{id}-metric-{key}">{label}</span>
			{#if key === 'profit' && help}<HelpHint title={label} text={help} />{/if}
		</dt>
		<dd
			class="value num"
			class:revenue={key === 'revenue'}
			class:costs={key === 'costs' || key === 'expenses'}
			class:workshop={key === 'workshop' || key === 'net'}
			class:profit={key === 'profit'}
		>
			{value}
		</dd>
		<dd class="hint">
			{hint}
			{#if key !== 'profit' && help}<HelpHint title={label} text={help} />{/if}
		</dd>
	</div>
{/snippet}

{#snippet line(label: string, x: ReportTotals, withBar: boolean)}
	<tr tabindex="0" use:rowMenu={(target) => reportMenu(target)}>
		<th scope="row" class="text">{label}</th>
		<td class="num">{x.orders}</td>
		<td class="num">{x.without_repair}</td>
		<td class="revenue-cell num">
			{formatMoney(x.revenue)}
			{#if withBar && x.revenue > 0}
				<meter aria-hidden="true" min="0" max={highestRevenue} value={x.revenue}></meter>
			{/if}
		</td>
		<td class="costs num">{formatMoney(x.costs)}</td>
		<td class="profit num">{formatMoney(x.profit)}</td>
		{#if !shares}
			<td class="num">{formatMoney(x.master_pay)}</td>
			<td class="num workshop">{formatMoney(x.workshop ?? x.profit - x.master_pay)}</td>
		{/if}
		{#if totals.waiver}<td class="num">{formatMoney(x.waiver)}</td>{/if}
		{#if totals.buyout}<td class="num">{formatMoney(x.buyout)}</td>{/if}
	</tr>
{/snippet}

<style>
	.report {
		display: grid;
		gap: var(--space-4);
		min-width: 0;
	}
	.intro,
	.count,
	.partial {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.count,
	.partial {
		font-size: var(--text-sm);
		color: var(--text-2);
		gap: var(--space-2);
	}
	.count strong {
		font-size: var(--text-lg);
		color: var(--text);
		background: var(--surface-3);
		padding: var(--space-0-5) var(--space-2);
		border-radius: var(--radius-sm);
	}
	.partial button {
		padding: 0;
		background: none;
		color: var(--accent-text);
		cursor: pointer;
		border: none;
		font: inherit;
	}
	.partial button:hover {
		text-decoration: underline;
	}
	.workshop {
		color: var(--accent-text);
	}
	.summary {
		padding: var(--space-3) 0 var(--space-5);
		border-bottom: 1px solid var(--border-strong);
	}
	h2 {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 650;
		line-height: var(--leading-tight);
	}
	.agreements {
		display: flex;
		flex-wrap: wrap;
		row-gap: var(--space-3);
		margin: var(--space-4) 0 0;
	}
	.metrics {
		display: grid;
		grid-template-columns: repeat(5, minmax(0, 1fr));
		margin: var(--space-4) 0 0;
	}
	.metric {
		min-width: 0;
		padding-inline: var(--space-4);
		border-inline-start: 1px solid var(--border-strong);
	}
	.metric:first-child {
		border-inline-start: 0;
	}
	dt {
		min-height: var(--control-sm);
		display: flex;
		align-items: center;
		gap: var(--space-1);
		font-size: var(--text-md);
		color: var(--text-2);
	}
	dd {
		margin: 0;
	}
	.value {
		margin-block: var(--space-1);
		font-size: var(--text-2xl);
		font-weight: 700;
		line-height: var(--leading-tight);
		overflow-wrap: anywhere;
	}
	.hint {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1);
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.revenue {
		color: var(--chart-1);
	}
	.costs {
		color: var(--warning-text);
	}
	.profit {
		color: var(--chart-3);
	}
	.timeline {
		min-width: 0;
	}
	.comparison {
		min-width: 0;
		overflow: hidden;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-md);
		background: var(--surface);
	}
	.comparison-head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-6);
		padding: var(--space-3);
		border-bottom: 1px solid var(--border);
	}
	.comparison-head :global([role='radiogroup']) {
		gap: var(--space-1);
		padding: 0;
		border: 0;
		background: none;
	}
	.comparison-head :global(label:has(input:checked)) {
		background: var(--accent-soft);
		color: var(--accent-text);
		box-shadow: none;
	}
	.scroll {
		overflow-x: auto;
	}
	.scroll:focus-visible {
		outline-offset: -2px;
	}
	table {
		width: 100%;
		min-width: 40rem;
		border-collapse: collapse;
	}
	th,
	td {
		padding: var(--space-2) var(--space-3);
		border-bottom: 1px solid var(--border);
		text-align: right;
		white-space: nowrap;
	}
	thead th {
		color: var(--text-2);
		font-size: var(--text-sm);
		font-weight: 500;
	}
	.text,
	.revenue-cell {
		text-align: left;
	}
	.revenue-cell {
		padding-inline-start: var(--space-5);
	}
	tbody th {
		font-weight: 500;
	}
	meter {
		display: block;
		appearance: none;
		box-sizing: border-box;
		width: 100%;
		height: var(--space-1);
		margin-block-start: var(--space-0-5);
		border: 0;
		border-radius: var(--radius-full);
		background: var(--border-strong);
	}
	meter::-webkit-meter-bar {
		height: 100%;
		border: 0;
		border-radius: var(--radius-full);
		background: var(--border-strong);
		box-shadow: none;
	}
	meter::-webkit-meter-optimum-value {
		border-radius: var(--radius-full);
		background: var(--chart-1);
	}
	meter::-moz-meter-bar {
		border-radius: var(--radius-full);
		background: var(--chart-1);
	}
	tfoot th,
	tfoot td {
		border: 0;
		background: var(--surface-3);
		font-weight: 650;
	}
	:global([data-width='sm']) .metrics,
	:global([data-width='xs']) .metrics {
		grid-template-columns: repeat(2, minmax(0, 1fr));
		row-gap: var(--space-4);
	}
	:global([data-width='sm']) .metrics .metric:last-child,
	:global([data-width='xs']) .metrics .metric:last-child {
		grid-column: span 2;
	}
	:global([data-width='sm']) .metric:nth-child(odd),
	:global([data-width='xs']) .metric:nth-child(odd) {
		border-inline-start: 0;
	}
</style>
