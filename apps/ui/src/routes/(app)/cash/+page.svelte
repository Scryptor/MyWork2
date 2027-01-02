<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import ArrowDownLeft from '@lucide/svelte/icons/arrow-down-left';
	import ArrowUpRight from '@lucide/svelte/icons/arrow-up-right';
	import ArrowLeftRight from '@lucide/svelte/icons/arrow-left-right';
	import Download from '@lucide/svelte/icons/download';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import Wallet from '@lucide/svelte/icons/wallet';
	import type { CashBook } from '$api/CashBook';
	import type { CashFilter } from '$api/CashFilter';
	import type { CashLine } from '$api/CashLine';
	import type { LegacyCashPoint } from '$api/LegacyCashPoint';
	import { app } from '#lib/app/context.svelte.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { cashBook, downloadCash, legacyCashReview } from '#lib/api/cash.js';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { batched } from '#lib/app/batched.js';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { createPagedList } from '#lib/app/paged-list.svelte.js';
	import { createListFilter } from '#lib/app/list-filter.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatFull, isoDay } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import { onOrderChanged, onOrderPaid } from '#lib/orders/events.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import DateRangePicker from '#lib/ui/DateRangePicker.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Tabs from '#lib/ui/Tabs.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import {
		viewFromSearch,
		viewToSearch,
		bookQuery,
		cashAccess,
		tabs,
		clearFilters,
		type CashView,
		type Tab
	} from '#lib/cash/view.js';
	import Overview from '#lib/cash/Overview.svelte';
	import LegacyCashDialog from '#lib/cash/LegacyCashDialog.svelte';
	import OpeningBreakdown from '#lib/cash/OpeningBreakdown.svelte';
	import Journal from '#lib/cash/Journal.svelte';
	import Filters from '#lib/cash/Filters.svelte';
	import Breakdown from '#lib/cash/Breakdown.svelte';
	import OperationDialog, { type Action } from '#lib/cash/OperationDialog.svelte';

	const access = $derived(cashAccess(app.me.permissions, app.cashSupported));
	const fallback = $derived(app.point ?? (app.points.length === 0 ? 0 : null));
	const view = $derived(
		viewFromSearch(page.url.searchParams, fallback, app.legacyCashReviewSupported)
	);
	let today = $state(isoDay(serverClock.now()));
	$effect(() => serverClock.watchDay(app.settings.timezone, (d) => (today = d)));
	const query = $derived(bookQuery(view, today));
	const key = $derived(JSON.stringify(query));
	const reversed = $derived(!!(query.from && query.to && query.from > query.to));
	const tabItems = Object.entries(tabs).map(([value, label]) => ({ value, label }));
	const points = $derived([
		{ value: 'all', label: 'Все точки' },
		{ value: '0', label: ru.order.noPoint },
		...app.points.map((p) => ({
			value: String(p.id),
			label: p.archived ? ru.order.pointArchived(p.name) : p.name
		}))
	]);
	const usable = $derived(view.point === 0 || app.activePoints.some((p) => p.id === view.point));
	const defaultPoint = $derived(usable ? (view.point ?? 0) : (app.point ?? 0));
	let pending: CashView | null = null;
	function navigate(change: (old: CashView) => CashView, replace = false) {
		const next = change(pending ?? view);
		const search = viewToSearch(next);
		if (search === viewToSearch(pending ?? view)) return;
		pending = next;
		void goto(resolve(`cash?${search}`), { replace, reset: false }).finally(() => {
			if (pending === next) pending = null;
		});
	}
	const filter = createListFilter({
		query: () => view.search ?? '',
		send: (q) => navigate((v) => ({ ...v, search: q || undefined }), true)
	});
	function change(fn: (v: CashView) => CashView) {
		filter.cancel();
		navigate((v) => fn({ ...v, search: filter.text || undefined }));
	}
	function clearSearch() {
		filter.cancel();
		filter.text = '';
	}
	function reset() {
		clearSearch();
		navigate(clearFilters);
	}
	function drill(tab: Tab, value: string) {
		clearSearch();
		navigate((v) => {
			const next = clearFilters(v);
			switch (tab) {
				case 'by_point':
					next.point = Number(value);
					break;
				case 'by_category':
					next.category = value;
					break;
				case 'by_employee':
					next.employee = value;
					break;
				case 'by_method':
					next.method = value;
					break;
			}
			return next;
		});
	}

	const scopeOf = (q: CashFilter) => JSON.stringify([q.from, q.to, q.point_id]);
	const scope = $derived(scopeOf(query));
	let loaded = $state.raw<{ result: CashBook; filters: CashFilter } | null>(null);
	const list = createPagedList<CashLine, CashFilter>(async (q, signal) => {
		const { offset, limit, ...filters } = q;
		const result = await cashBook({ ...filters, limit, offset }, signal);
		if (!signal?.aborted && !offset) loaded = { result, filters };
		return result;
	});
	const denied = $derived(list.error?.status === 401 || list.error?.status === 403);
	const failed = $derived(!!list.error && (denied || list.rows.length === 0));
	// При смене фильтров строки журнала нужно дождаться заново. Сводка и её
	// расшифровка остаются актуальны для той же точки и периода.
	const summary = $derived(
		access.view && !reversed && !failed && loaded && scopeOf(loaded.filters) === scope
			? loaded.result
			: null
	);
	const book = $derived(JSON.stringify(loaded?.filters) === key ? summary : null);
	const filtered = $derived(
		query.search !== undefined ||
			query.method !== undefined ||
			query.kind !== undefined ||
			query.category !== undefined ||
			query.employee !== undefined
	);
	const openingQuery = $derived.by(() => {
		if (!summary || !app.cashOpeningSupported || !loaded?.filters.from) return null;
		const { from, point_id } = loaded.filters;
		return { day: from, ...(point_id !== undefined && { point_id }) };
	});
	let expanded = $state(false);
	let openingButton = $state<HTMLButtonElement>();
	$effect(() => {
		void scope;
		expanded = false;
		loaded = null;
	});
	$effect(() => {
		if (failed) loaded = null;
	});
	$effect(() => {
		void key;
		if (!access.view || reversed) {
			loaded = null;
			list.dispose();
			return;
		}
		untrack(() => list.load(query));
	});
	$effect(() => () => list.dispose());
	const canReview = $derived(access.manage && app.legacyCashReviewSupported && !denied);
	let reviewVersion = $state(0);
	let reviewPoints = $state.raw<LegacyCashPoint[]>([]);
	let reviewPoint = $state<number | null>(null);
	let reviewError = $state('');
	const pendingPoints = $derived(
		reviewPoints.filter((p) => p.pending && (view.point === null || p.point_id === view.point))
	);
	// Решение хранится на всю мастерскую. Фильтры и период журнала на него не влияют.
	$effect(() => {
		void reviewVersion;
		reviewError = '';
		if (!canReview) {
			reviewPoint = null;
			reviewPoints = [];
			return;
		}
		const controller = new AbortController();
		legacyCashReview({ limit: 1 }, controller.signal).then(
			(result) => {
				if (!controller.signal.aborted) reviewPoints = result.points;
			},
			(e) => {
				if (controller.signal.aborted) return;
				if (e instanceof ApiError && (e.status === 401 || e.status === 403)) reviewPoint = null;
				reviewPoints = [];
				reviewError = errorReason(e);
			}
		);
		return () => controller.abort();
	});
	function refresh() {
		list.refresh();
		reviewVersion++;
	}
	$effect(() => {
		if (!access.view || reversed) return;
		const { call, cancel } = batched(refresh, 160);
		const local = onOrderChanged(call);
		const paid = onOrderPaid(call);
		const remote = watchListChanges('orders', call);
		window.addEventListener('focus', call);
		return () => {
			cancel();
			local();
			paid();
			remote();
			window.removeEventListener('focus', call);
		};
	});

	let action = $state.raw<Action | null>(null);
	let exporting = $state(false);
	async function download() {
		exporting = true;
		try {
			await downloadCash(query);
		} catch (error) {
			toast.show({ tone: 'danger', message: errorReason(error) });
		} finally {
			exporting = false;
		}
	}
	function saved() {
		action = null;
		refresh();
		toast.show({ tone: 'success', message: 'Операция записана' });
	}
	function reviewFromOpening(point: number | null) {
		action = null;
		reviewPoint =
			reviewPoints.find((p) => p.point_id === point)?.point_id ??
			pendingPoints[0]?.point_id ??
			reviewPoints[0]?.point_id ??
			null;
	}
	function openOrder(
		id: number,
		rows: () => ReadonlyArray<Pick<CashLine, 'order_id'>> = () => list.rows
	) {
		void orderPanel.open(id, {
			neighbors: () => [
				...new Set(rows().flatMap((row) => (row.order_id === null ? [] : [row.order_id])))
			],
			back: { label: 'В кассу', href: resolve(`cash?${viewToSearch(view)}`) }
		});
	}
</script>

<svelte:head><title>{ru.app.cash}</title></svelte:head>

{#snippet exportButton()}
	<Button busy={exporting} disabled={!book} icon={Download} onclick={() => void download()}
		>В Excel</Button
	>
{/snippet}

<div class="cash" class:phone={display.phone}>
	<header>
		<h1>{ru.app.cash}</h1>
		{#if access.export && display.phone}{@render exportButton()}{/if}
		{#if access.income || access.manage || (access.export && !display.phone)}
			<div class="actions">
				{#if access.income}
					<Button
						variant="primary"
						icon={ArrowDownLeft}
						onclick={() => (action = { kind: 'income', point: defaultPoint })}>Приход</Button
					>
				{/if}
				{#if access.manage}
					<Button
						icon={ArrowUpRight}
						onclick={() => (action = { kind: 'expense', point: defaultPoint })}>Расход</Button
					>
					<Button
						icon={ArrowLeftRight}
						disabled={!app.activePoints.length}
						onclick={() => (action = { kind: 'transfer', point: defaultPoint })}>Перемещение</Button
					>
				{/if}
				{#if access.export && !display.phone}{@render exportButton()}{/if}
			</div>
		{/if}
	</header>
	{#if !app.cashSupported}
		<EmptyState
			icon={Wallet}
			title="Обновите сервер для работы с кассой"
			description="До обновления принимайте платежи в карточке заказа."
		/>
	{:else if !access.view}
		<EmptyState
			icon={Wallet}
			title="Нет доступа к кассе"
			description="Для раздела нужно право «Просмотр кассы»."
		/>
	{:else}
		<div class="controls">
			<DateRangePicker
				kind={view.period}
				from={view.from}
				to={view.to}
				{today}
				title="Период кассы"
				onchange={(period, from, to) => change((v) => ({ ...v, period, from, to }))}
			/>
			<div class="point">
				<Select
					ariaLabel="Точка"
					items={points}
					bind:value={
						() => (view.point === null ? 'all' : String(view.point)),
						(value) =>
							change((v) => ({ ...v, point: !value || value === 'all' ? null : Number(value) }))
					}
				/>
			</div>
			<IconButton
				icon={RefreshCw}
				label="Обновить кассу"
				disabled={list.loading || reversed}
				onclick={() => {
					list.load(query);
					reviewVersion++;
				}}
			/>
			{#if book && view.point !== null}
				<div class="shift">
					{#if book.shift}
						{@const shift = book.shift}
						<span title={shift.employee}
							>{display.phone
								? 'Наличные в смене'
								: 'Смена с ' + formatFull(shift.opened_at) + ' · ожидается'}
							<strong class="num">{formatMoney(shift.expected)}</strong></span
						>
						{#if access.income}
							<Button
								onclick={() => (action = { kind: 'close_shift', point: view.point ?? 0, shift })}
								>Закрыть смену</Button
							>
						{/if}
					{:else if access.income && usable}
						<Button onclick={() => (action = { kind: 'open_shift', point: defaultPoint })}
							>Открыть смену</Button
						>
					{/if}
				</div>
			{:else if view.point === null && access.income}
				<span class="guide">Для сверки смены выберите точку</span>
			{/if}
		</div>
		{#if reversed}
			<Callout tone="warning">{ru.period.reversed}</Callout>
		{:else}
			{#if summary}
				<Overview
					book={summary}
					legacyAmount={pendingPoints.length
						? pendingPoints.reduce((sum, p) => sum + p.amount, 0)
						: null}
					onreview={() => (reviewPoint = pendingPoints[0]?.point_id ?? null)}
					{expanded}
					bind:openingButton
					ontoggle={openingQuery ? () => (expanded = !expanded) : undefined}
					onmethod={(v) => drill('by_method', v)}
					onopening={access.manage
						? () => (action = { kind: 'opening', point: defaultPoint })
						: undefined}
				/>
				{#if reviewError}
					<Callout tone="danger" title="Не удалось проверить предоплаты MyWork 2">
						{reviewError}
						{#snippet actions()}<Button onclick={() => reviewVersion++}>Повторить</Button>{/snippet}
					</Callout>
				{/if}
				{#if expanded && openingQuery}
					{#key summary.totals.opening}
						<OpeningBreakdown
							query={openingQuery}
							book={summary}
							filtered={!book || filtered}
							onorder={openOrder}
							onrefresh={() => list.load(query)}
							onclose={() => {
								expanded = false;
								openingButton?.focus();
							}}
						/>
					{/key}
				{/if}
			{:else if !failed}
				<Skeleton height="7rem" radius="md" />
			{/if}
			<Tabs
				items={tabItems}
				bind:value={() => view.tab, (tab) => change((v) => ({ ...v, tab: tab as Tab }))}
			/>
			{#if view.tab === 'journal'}
				<Filters {view} {book} {filter} onchange={change} onreset={reset} />
			{/if}
			{#if failed && list.error}
				<Callout tone="danger" title="Не удалось обновить кассу"
					>{errorReason(list.error)}
					{#snippet actions()}<Button onclick={() => list.load(query)}>Повторить</Button>{/snippet}
				</Callout>
			{:else if book}
				{#if view.tab === 'journal'}
					<Journal
						rows={list.rows}
						{filtered}
						total={list.total}
						{access}
						scope={view.point}
						loading={list.loading}
						onmore={list.error ? undefined : () => list.loadMore()}
						onorder={openOrder}
						onemployee={(employee) => drill('by_employee', employee)}
						onaction={(a) => (action = a)}
					/>
					{#if list.error}
						<Callout tone="danger" title="Не удалось загрузить следующие операции">
							{errorReason(list.error)}
							{#snippet actions()}<Button onclick={() => list.loadMore()}>{ru.common.retry}</Button
								>{/snippet}
						</Callout>
					{/if}
				{:else}
					{@const tab = view.tab}
					<Breakdown {tab} rows={book[tab]} onselect={(v) => drill(tab, v)} />
				{/if}
			{/if}
		{/if}
		{#if reviewPoint !== null && canReview}
			<LegacyCashDialog
				pointId={reviewPoint}
				points={reviewPoints}
				onorder={(id, rows) => {
					reviewPoint = null;
					openOrder(id, () => rows);
				}}
				onmanual={(point) => {
					reviewPoint = null;
					action = { kind: 'opening', point, unspecified: true };
				}}
				ondone={(result) => {
					reviewPoint = null;
					reviewPoints = result.points;
					refresh();
					toast.show({ tone: 'success', message: 'Сверка сохранена' });
				}}
				onclose={() => {
					reviewPoint = null;
					refresh();
				}}
			/>
		{:else if action}
			<OperationDialog
				{action}
				{today}
				ondone={saved}
				onlegacy={canReview && reviewPoints.length ? reviewFromOpening : undefined}
				onclose={() => {
					action = null;
					refresh();
				}}
			/>
		{/if}
	{/if}
</div>

<style>
	.cash {
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		height: 100%;
		padding: var(--space-4);
		overflow: auto;
	}
	.cash > :global(*) {
		min-width: 0;
		flex-shrink: 0;
	}
	header,
	.controls,
	.actions,
	.shift {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	header {
		justify-content: space-between;
		gap: var(--space-3);
	}
	h1 {
		margin: 0;
		font-size: var(--text-2xl);
		line-height: var(--leading-tight);
	}
	.point {
		flex: 0 1 var(--sidebar-width);
		min-width: 0;
	}
	.shift,
	.guide {
		margin-inline-start: auto;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.shift strong {
		color: var(--text);
		font-size: var(--text-md);
	}
	.phone {
		padding: var(--space-3);
	}
	.phone .actions,
	.phone .shift {
		width: 100%;
		justify-content: space-between;
	}
	.phone .actions :global(.btn) {
		flex-grow: 1;
	}
	.phone .point {
		flex: 1 1 calc(var(--sidebar-width) / 2);
	}
	.phone .shift,
	.phone .guide {
		margin-inline-start: 0;
	}
</style>
