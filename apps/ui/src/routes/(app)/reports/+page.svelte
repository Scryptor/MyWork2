<!-- Вид отчёта и выбранная строка живут в адресе. При смене вкладки отменяем прежний запрос. -->
<script lang="ts">
	import ChartColumn from '@lucide/svelte/icons/chart-column';
	import { tick, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { ReceiptsReport } from '$api/ReceiptsReport';
	import ReceiptsReportView from '#lib/reports/ReceiptsReport.svelte';
	import type { DebtReport } from '$api/DebtReport';
	import type { MovesReport } from '$api/MovesReport';
	import type { ReportTotals } from '$api/ReportTotals';
	import type { OrderReport } from '$api/OrderReport';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { watchListChanges } from '#lib/api/order-events.js';
	import {
		debtReport,
		downloadOrderReport,
		movesReport,
		orderReport,
		receiptsReport
	} from '#lib/api/reports.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { formatDateRange, isoDay } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { onOrderChanged, onOrderPaid } from '#lib/orders/events.js';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import DebtsReport from '#lib/reports/DebtsReport.svelte';
	import HandoffsReport from '#lib/reports/HandoffsReport.svelte';
	import MovesReportView from '#lib/reports/MovesReport.svelte';
	import OrdersReport from '#lib/reports/OrdersReport.svelte';
	import ReportOrdersPanel from '#lib/reports/ReportOrdersPanel.svelte';
	import ReportFilters from '#lib/reports/ReportFilters.svelte';
	import ReportHeader from '#lib/reports/ReportHeader.svelte';
	import StockReport from '#lib/reports/StockReport.svelte';
	import {
		movesQuery,
		pointQuery,
		reportQuery,
		reportTab,
		reportViewFromSearch,
		reportViewToSearch,
		stockQuery,
		type ReportView
	} from '#lib/reports/view.js';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Tabs from '#lib/ui/Tabs.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';

	const t = ru.reports;

	const canView = $derived(app.can('reports_view'));
	const view = $derived(reportViewFromSearch(page.url.searchParams));
	/** The enterprise's local day by the server's clock, not the browser's UTC day. */
	let today = $state(isoDay(serverClock.now()));
	$effect(() => serverClock.watchDay(app.settings.timezone, (day) => (today = day)));
	// В полночь держим исходный диапазон до сохранения или отмены черновика.
	// Редактор при этом знает новый день и запросит подтверждение прошедших дат.
	let editDay = $state<string | null>(null);
	const rangeDay = $derived(editDay ?? today);
	const query = $derived(reportQuery(view, rangeDay));
	const handoffs = $derived(view.tab === 'handoffs');
	const moves = $derived(view.tab === 'moves');
	const debts = $derived(view.tab === 'debts');
	const receipts = $derived(view.tab === 'receipts');
	const stock = $derived(view.tab === 'stock');
	const canStock = $derived(app.stockOperationsSupported && app.can('stock_view'));
	/** What is asked for the tab shown: the tabs never ask for each other's report. */
	const queryKey = $derived(
		debts
			? 'debts'
			: JSON.stringify(moves || receipts ? [view.tab, movesQuery(view, today)] : query)
	);
	const tabItems = $derived([
		{ value: 'orders', label: t.orders },
		{ value: 'handoffs', label: t.handoffs },
		{ value: 'receipts', label: t.receipts },
		...(canStock ? [{ value: 'stock', label: ru.stock.title }] : []),
		{ value: 'moves', label: t.moves },
		{ value: 'debts', label: t.debts }
	]);
	/** An end earlier than the start is shown at the field «По»; there is nothing to ask. */
	const reversed = $derived(
		!debts &&
			view.period === 'custom' &&
			view.from !== null &&
			view.to !== null &&
			view.to < view.from
	);

	let financeDirty = $state(false);
	let financeSaving = $state(false);
	let showShares = $state(false);
	let requestedView = $state.raw<ReportView | null>(null);
	let resolveDiscard = $state.raw<((ok: boolean) => void) | null>(null);
	const controls = $derived(requestedView ?? view);

	function sameReport(next: ReportView) {
		return next.tab === view.tab && JSON.stringify(reportQuery(next, rangeDay)) === queryKey;
	}
	async function askDiscard(next: ReportView | null) {
		if (resolveDiscard) return false;
		requestedView = next;
		if (financeSaving) {
			// Запись уже отправлена. Возвращаем переключатели к текущему отчёту.
			await tick();
			requestedView = null;
			return false;
		}
		return new Promise<boolean>((resolve) => {
			resolveDiscard = resolve;
		});
	}
	function decideDiscard(ok: boolean) {
		if (!resolveDiscard) return;
		if (ok) financeDirty = false;
		resolveDiscard(ok);
		resolveDiscard = null;
		requestedView = null;
	}
	// Ссылки, история браузера и перезагрузка. Расшифровка столбика сохраняет тот же редактор.
	leaveGuard({
		editor: () => loadedKey,
		unsaved: () => financeDirty || financeSaving,
		saved: () => askDiscard(null),
		skip: (nav) =>
			!nav.willUnload &&
			!!nav.to &&
			nav.to.url.pathname === page.url.pathname &&
			sameReport(reportViewFromSearch(nav.to.url.searchParams))
	});

	// Следующее изменение фильтра учитывает переход, который ещё не завершился.
	let pending: ReportView | null = null;
	async function navigate(change: (v: ReportView) => ReportView, replace = false) {
		if ((view.point || handoffs) && orderPanel.id !== null && !(await orderPanel.close())) return;
		const next = change({ ...(pending ?? view), point: undefined });
		const search = reportViewToSearch(next);
		if (search === reportViewToSearch(pending ?? view)) return;
		if ((financeDirty || financeSaving) && !sameReport(next) && !(await askDiscard(next))) return;
		pending = next;
		const arrived = goto(search ? resolve(`reports?${search}`) : resolve('reports'), {
			replace,
			reset: false
		});
		void arrived.finally(() => {
			if (pending === next) pending = null;
		});
	}

	let report = $state.raw<OrderReport | null>(null);
	let outstanding = $state.raw<DebtReport | null>(null);
	let debtsStale = $state(false);
	let received = $state.raw<ReceiptsReport | null>(null);
	let transfers = $state.raw<MovesReport | null>(null);
	let loading = $state(false);
	const stale = $derived(loading || (debts && debtsStale));
	let error = $state<string | null>(null);
	let controller: AbortController | null = null;

	let loadedKey = $state('');
	const selected = $derived(
		report && loadedKey === queryKey ? report.timeline.findIndex((p) => p.start === view.point) : -1
	);
	const details = $derived(
		report && selected >= 0
			? pointQuery(query, report.step, report.timeline[selected]!.start)
			: null
	);
	const periodLabel = $derived(details ? formatDateRange(details.from, details.to) : '');

	function selectPoint(index: number) {
		const point = report?.timeline[index];
		if (!point?.totals.orders || loadedKey !== queryKey) return;
		navigate((v) => ({ ...v, point: point.start }), true);
	}

	let revision = $state(0);
	$effect(() => {
		if (!canView || stock || reversed || (!debts && orderPanel.id !== null)) return;
		// После оплаты нельзя копировать старый долг даже в ожидании обновления
		// или с открытой панелью. Другие отчёты ждут закрытия панели.
		let timer: ReturnType<typeof setTimeout> | undefined;
		function refresh() {
			if (debts) {
				debtsStale = true;
				controller?.abort();
			}
			if (timer !== undefined) return;
			timer = setTimeout(() => {
				timer = undefined;
				revision++;
			}, 150);
		}
		const stopLocal = onOrderChanged(refresh);
		const stopPayments = debts || receipts ? onOrderPaid(refresh) : undefined;
		const stopRemote = moves ? undefined : watchListChanges('orders', refresh);
		return () => {
			clearTimeout(timer);
			stopLocal();
			stopPayments?.();
			stopRemote?.();
		};
	});
	let wasViewingOrder = false;
	$effect(() => {
		const viewing = orderPanel.id !== null;
		if (wasViewingOrder && !viewing && !debts) untrack(() => revision++);
		wasViewingOrder = viewing;
	});

	async function load(
		tab: ReportView['tab'],
		ask: typeof query,
		ask2: ReturnType<typeof movesQuery>
	) {
		controller?.abort();
		const mine = new AbortController();
		controller = mine;
		loading = true;
		error = null;
		try {
			if (tab === 'debts') {
				const next = await debtReport(mine.signal);
				if (controller !== mine || mine.signal.aborted) return;
				outstanding = next;
				debtsStale = false;
			} else if (tab === 'receipts') {
				const next = await receiptsReport(ask2, mine.signal);
				if (controller !== mine) return;
				received = next;
			} else if (tab === 'moves') {
				const next = await movesReport(ask2, mine.signal);
				if (controller !== mine) return;
				transfers = next;
			} else {
				const next = await orderReport(ask, mine.signal);
				if (controller !== mine) return;
				loadedKey = JSON.stringify(ask);
				report = next;
			}
		} catch (e) {
			// Called off by a newer view: its answer is the one to show.
			if (controller !== mine || mine.signal.aborted) return;
			if (tab === 'debts') outstanding = null;
			else if (tab === 'moves') transfers = null;
			else if (tab === 'receipts') received = null;
			else {
				// Ошибка фонового запроса не должна уничтожать черновик. При отказе в доступе
				// или при другом фильтре прежние суммы показывать нельзя.
				const temporary = e instanceof ApiError && (e.status === 0 || e.status >= 500);
				if (!temporary || loadedKey !== JSON.stringify(ask)) report = null;
			}
			error = errorReason(e);
		} finally {
			if (controller === mine) loading = false;
		}
	}

	/** Цену или состав заказов могли изменить с другого рабочего места после открытия отчёта. */
	function syncTotals(totals: ReportTotals) {
		const previous = report?.timeline[selected]?.totals;
		if (!previous || loading) return;
		const fields = Object.keys(totals) as (keyof ReportTotals)[];
		if (fields.some((key) => previous[key] !== totals[key])) {
			void load(view.tab, query, movesQuery(view, today));
		}
	}

	$effect(() => {
		void queryKey;
		void revision;
		if (!canView || reversed || handoffs || stock) {
			untrack(() => {
				controller?.abort();
				controller = null;
				report = null;
				transfers = null;
				received = null;
				error = null;
				loading = false;
			});
			return;
		}
		untrack(() => void load(view.tab, query, movesQuery(view, today)));
	});
	$effect(() => () => controller?.abort());

	let exporting = $state(false);
	async function exportFile() {
		if (financeDirty || financeSaving || reversed || error) return;
		exporting = true;
		try {
			await downloadOrderReport(query);
		} catch (e) {
			toast.show({
				message: `${t.exportFailed}: ${errorReason(e)}`,
				tone: 'danger'
			});
		} finally {
			exporting = false;
		}
	}
</script>

<svelte:head><title>{t.title}</title></svelte:head>

{#if !canView}
	<div class="reports">
		<ReportHeader orders={false} onexport={exportFile} />
		<EmptyState icon={ChartColumn} title={t.noAccess} />
	</div>
{:else}
	<div class="reports" class:phone={display.phone}>
		<ReportHeader
			orders={view.tab === 'orders'}
			{exporting}
			disabled={reversed || financeDirty || financeSaving || !!error}
			onexport={exportFile}
		/>
		<Tabs
			items={tabItems}
			bind:value={
				() => controls.tab,
				(tab) =>
					navigate((v) => ({
						...v,
						tab: reportTab(tab),
						servicePointId: tab !== 'stock' && v.servicePointId === 0 ? undefined : v.servicePointId
					}))
			}
		/>
		{#if !debts && (!stock || canStock)}
			<ReportFilters
				view={controls}
				today={rangeDay}
				onchange={(change, replace) =>
					navigate((v) => ({ ...change(v), handoffPage: undefined }), replace)}
			/>
		{/if}
		{#if error}
			<Callout tone="danger" title={t.loadFailed}>
				{error}
				{#snippet actions()}
					<Button onclick={() => void load(view.tab, query, movesQuery(view, today))}
						>{ru.common.retry}</Button
					>
				{/snippet}
			</Callout>
		{/if}
		{#if stock}
			{#if !canStock}
				<EmptyState
					title={app.stockOperationsSupported
						? 'Нет доступа к складу'
						: 'Для складского отчёта обновите сервер'}
				/>
			{:else if !reversed}
				<StockReport query={stockQuery(view, today)} />
			{/if}
		{:else if handoffs && !reversed}
			<HandoffsReport
				{view}
				{today}
				{revision}
				onchange={(change, replace) => {
					// Итоги могли прийти уже после открытия заказа. Исправление адреса подождёт закрытия.
					if (!replace || orderPanel.id === null) void navigate(change, replace);
				}}
				onorder={(id, ids) =>
					void orderPanel.open(id, {
						neighbors: () => ids,
						back: { label: t.backToHandoffs, href: resolve(`reports?${reportViewToSearch(view)}`) }
					})}
			/>
		{:else if debts ? outstanding : moves ? transfers : receipts ? received : report && loadedKey === queryKey}
			<div class="body" class:stale aria-busy={stale}>
				{#if debts && outstanding}
					<DebtsReport
						report={outstanding}
						{stale}
						clientId={view.clientId}
						onclient={(clientId) => navigate((v) => ({ ...v, clientId }), true)}
						onorder={(id, ids, payment) =>
							void orderPanel.open(id, {
								action: payment ? { kind: 'pay' } : undefined,
								neighbors: () => ids,
								back: { label: t.backToDebts, href: resolve(`reports?${reportViewToSearch(view)}`) }
							})}
					/>
				{:else if receipts && received}
					<ReceiptsReportView report={received} />
				{:else if moves && transfers}
					<MovesReportView
						report={transfers}
						onorder={(id, ids) => void orderPanel.open(id, { neighbors: () => [...ids] })}
					/>
				{:else if report}
					{#key loadedKey}
						<OrdersReport
							{report}
							{query}
							{today}
							canCash={app.can('cash_view')}
							onclearfilters={() =>
								navigate((v) => ({
									...v,
									masterUserId: undefined,
									brand: undefined,
									deviceType: undefined,
									source: undefined
								}))}
							oneditstate={(dirty, saving) => {
								financeDirty = dirty;
								financeSaving = saving;
								if (dirty || saving) editDay ??= today;
								else editDay = null;
							}}
							onreload={(submitted) => {
								if (
									submitted?.finance?.history &&
									report?.finance?.history &&
									submitted.finance.history.version > report.finance.history.version
								) {
									report = submitted;
								}
								revision++;
							}}
							onshares={(shares) => {
								showShares = shares;
							}}
							groupBy={view.groupBy}
							groupChoice={controls.groupBy}
							selectedPoint={selected}
							onpointselect={selectPoint}
							ongroupchange={(groupBy) => navigate((v) => ({ ...v, groupBy }))}
						/>
					{/key}
				{/if}
			</div>
		{:else if loading}
			<Skeleton height="8rem" radius="md" />
		{/if}
	</div>
{/if}

{#if resolveDiscard}
	<ConfirmDialog
		bind:open={
			() => !!resolveDiscard,
			(open) => {
				if (!open) decideDiscard(false);
			}
		}
		title={t.finance.discardTitle}
		description={t.finance.discardBody}
		confirmLabel={t.finance.discard}
		onconfirm={() => decideDiscard(true)}
	/>
{/if}

{#if canView && view.tab === 'orders' && details}
	<ReportOrdersPanel
		open
		title={t.issuedFor(periodLabel)}
		query={details}
		showOrderPay={!showShares}
		onloaded={syncTotals}
		{revision}
		onclose={() => navigate((v) => v, true)}
		onorder={(id, ids) =>
			void orderPanel.open(id, {
				neighbors: () => ids,
				back: {
					label: t.backToPeriod(periodLabel),
					href: resolve(`reports?${reportViewToSearch(view)}`)
				}
			})}
	/>
{/if}

<style>
	.reports {
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		height: 100%;
		padding: var(--space-4);
		overflow-y: auto;
	}
	.reports.phone {
		padding: var(--space-3);
	}
	.reports.phone :global(.mw-tabs-list) {
		flex-wrap: wrap;
		gap: var(--space-1);
	}
	.reports.phone :global(.mw-tab) {
		padding-inline: var(--space-2);
	}
	.body {
		min-width: 0;
	}
	/* While the new answer comes, the old one stays and fades. */
	.stale {
		opacity: 0.6;
	}
</style>
