<!-- The main screen «Заказы» (spec 6.1, 6.12): quick filters, the list filter, «Фильтры ▾», the table
     (cards on a phone). The view lives in the address: view.ts reads and writes it. -->
<script lang="ts">
	import { display } from '#lib/design/prefs.svelte.js';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Clock from '@lucide/svelte/icons/clock';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import X from '@lucide/svelte/icons/x';
	import { tick, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { MasterUser } from '$api/MasterUser';
	import type { OrderListItem } from '$api/OrderListItem';
	import type { Status } from '$api/Status';
	import { errorMessage } from '#lib/api/client.js';
	import { getClient } from '#lib/api/clients.js';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { handoffPeople } from '#lib/api/orders.js';
	import { orderMenu } from '#lib/context-menu/order-menu.js';
	import { sameValue } from '#lib/orders/merge.js';
	import { listMasters } from '#lib/api/masters.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { summary } from '#lib/app/summary.svelte.js';
	import { toastPageFailure } from '#lib/app/page-failure.svelte.js';
	import { createListFilter } from '#lib/app/list-filter.svelte.js';
	import {
		countLabel,
		displayName,
		formatFull,
		formatMoney,
		formatPhone,
		formatRelative,
		shortName
	} from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import BulkIssuedDateDialog from '#lib/orders/BulkIssuedDateDialog.svelte';
	import { failureText, performBulk, type BulkChange, type BulkResult } from '#lib/orders/bulk.js';
	import { orderColumns } from '#lib/orders/columns.js';
	import DeleteOrderButton from '#lib/orders/DeleteOrderButton.svelte';
	import DeleteOrderDialog from '#lib/orders/DeleteOrderDialog.svelte';
	import { canDeleteOrder, prepareSelectedDelete } from '#lib/orders/deletion.js';
	import { onOrderChanged } from '#lib/orders/events.js';
	import ExportOrdersButton from '#lib/export/ExportOrdersButton.svelte';
	import FiltersMenu from '#lib/orders/FiltersMenu.svelte';
	import { createOrderList, watchLocalListChanges } from '#lib/orders/list.svelte.js';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import QuickFilters from '#lib/orders/QuickFilters.svelte';
	import { savedViews } from '#lib/orders/saved-views.svelte.js';
	import {
		appliedFilters,
		deviceOf,
		displayedChips,
		handoffLabel,
		handoffName,
		handoffPersonLabels,
		hasFilters,
		isOverdueDiagnostics,
		quickFilterItems,
		orderColumnText,
		orderNumberBadges,
		orderAmountText,
		settlementLabel,
		remaining,
		resetFilters,
		viewFromSearch,
		viewToQuery,
		viewToSearch,
		withChips,
		withoutFilter,
		type OrderFilters,
		type OrdersView
	} from '#lib/orders/view.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import FlagIcons from '#lib/ui/FlagIcons.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import InfiniteList from '#lib/ui/InfiniteList.svelte';
	import ListCard from '#lib/ui/ListCard.svelte';
	import StatusBadge from '#lib/ui/StatusBadge.svelte';
	import DataTable from '#lib/ui/table/DataTable.svelte';
	import type { DocumentKind } from '$api/DocumentKind';
	import BulkPrintMenu from '#lib/print/BulkPrintMenu.svelte';
	import {
		batch,
		printBatch,
		savePdfBatch,
		showBatchResult,
		stopBatch
	} from '#lib/print/print.svelte.js';
	import SelectionBar from '#lib/ui/table/SelectionBar.svelte';
	import type { RowId } from '#lib/ui/table/types.js';
	import ListFilterField from '#lib/app/ListFilterField.svelte';
	import Button from '#lib/ui/Button.svelte';
	import VisuallyHidden from '#lib/ui/VisuallyHidden.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const t = ru.orders;

	const view = $derived(viewFromSearch(page.url.searchParams, app.me.permissions));

	// The list filter: its text is ahead of the address while the user types.
	const filter = createListFilter({
		query: () => view.query,
		send: (value) => navigate({ ...view, query: value }, true)
	});

	/** The view goes to the address; focus and scroll stay where they are. */
	function navigate(next: OrdersView, replace: boolean) {
		const search = viewToSearch(next);
		if (search === viewToSearch(view)) return;
		void goto(search ? resolve(`orders?${search}`) : resolve('orders'), { replace, reset: false });
	}
	/** A click on a chip, a filter, a column: a new entry of the history, with the text as typed. */
	function change(fn: (v: OrdersView) => OrdersView) {
		filter.cancel();
		navigate(fn({ ...view, query: filter.text }), false);
	}

	// The rows: a new view (or point, or statuses) loads anew and drops the selection.
	const list = createOrderList();
	const query = $derived(viewToQuery(view, app.statuses, app.point));
	const byHandoff = $derived(!!(query.receiver || query.issuer || query.handoff_person));
	const queryKey = $derived(JSON.stringify([app.me.user_id, app.me.permissions, query]));
	let selected = $state.raw(new Set<RowId>());
	$effect(() => {
		void queryKey;
		untrack(() => {
			list.load(query);
			selected = new Set();
			deleteOpen = false;
		});
	});
	toastPageFailure(() => list, t.loadFailed);

	// При переходе к просроченной диагностике в том же списке срок мог измениться на другой станции.
	const overdueDiagnostics = $derived(view.attention === 'longDiagnostics');
	$effect(() => {
		void overdueDiagnostics;
		summary.refresh(app.point);
	});
	$effect(() =>
		onOrderChanged((o, change) => {
			// После удаления из списка перечитываем строки один раз для всей группы.
			if (change === 'deleted' && deleteOpen) return;
			// A new order (intake) may belong to the view: the rows come again, the old ones stay meanwhile.
			if (change === 'deleted' || (change === 'created' && byHandoff)) list.refresh();
			else if (change === 'created') list.load(query);
			else if (!byHandoff) list.replace(o, app.statusById(o.status_id)?.kind);
			summary.refresh(app.point);
		})
	);
	$effect(() => {
		const stop = watchListChanges('orders', () => list.refresh(), 300);
		return () => {
			deleteOpen = false;
			stop();
			list.dispose();
		};
	});
	$effect(() => watchLocalListChanges(list, app.me.open_mode, byHandoff));
	$effect(() => list.watchDay(app.settings.timezone));
	const quick = $derived(quickFilterItems(app.statuses, summary.current));
	const anyOrders = $derived(
		summary.current === null || summary.current.by_status.some((c) => c.count > 0)
	);

	// «Клиент: …» of a client chosen in Ctrl K.
	const clientId = $derived(view.clientId);
	let clientName = $state<string | null>(null);
	$effect(() => {
		const id = clientId;
		clientName = null;
		if (id === null) return;
		let current = true;
		getClient(id).then(
			(c) => {
				if (current) clientName = displayName(c.full_name);
			},
			() => {
				if (current) clientName = `№ ${id}`;
			}
		);
		return () => {
			current = false;
		};
	});
	// The names of the masters for the chips of the filters; without them a chip says «№ 5».
	let allMasters = $state.raw<MasterUser[]>([]);
	$effect(() => {
		let current = true;
		listMasters().then(
			(list) => {
				if (current) allMasters = list;
			},
			() => {}
		);
		return () => {
			current = false;
		};
	});
	// Одни и те же имена для обоих полей и выбранных фильтров, в том числе при открытии ссылки.
	let filtersOpen = $state(false);
	let people = $state.raw(handoffPersonLabels([]));
	$effect(() => {
		if (!filtersOpen && !byHandoff) return;
		const controller = new AbortController();
		const { signal } = controller;
		handoffPeople(signal).then(
			(list) => {
				if (!signal.aborted) people = handoffPersonLabels(list);
			},
			(e) => {
				if (!signal.aborted && filtersOpen)
					toast.show({ message: errorMessage(e), tone: 'danger' });
			}
		);
		return () => controller.abort();
	});
	const applied = $derived(
		appliedFilters(view, {
			people,
			statusName: (id) => app.statusById(id)?.name,
			pointName: (id) => app.points.find((p) => p.id === id)?.name,
			clientName,
			masterName: (id) => allMasters.find((m) => m.id === id)?.display_name
		})
	);
	const filtered = $derived(hasFilters(view));

	/** The filters come from the menu: the address may not have caught up with them yet. */
	async function saveView(name: string, filters: OrderFilters) {
		savedViews.add(name, viewToSearch({ ...view, query: filter.text, filters }));
		// Toasts wait for the dialog to go.
		await tick();
		toast.show({ message: t.viewSaved(name.trim()), tone: 'success' });
	}

	// Действия над выбранными строками выполняются по одному заказу за раз.
	const canEdit = $derived(app.can('orders_edit'));
	const canAssignMaster = $derived(canEdit && app.can('order_master_assign'));
	const anySelected = $derived(selected.size > 0);
	const selectedOrders = $derived(list.rows.filter((r) => selected.has(r.id)));
	const printProgress = $derived(batch.progress);
	let bulkBusy = $state(false);
	let deleteOpen = $state(false);
	const selectionLocked = $derived(bulkBusy || deleteOpen || printProgress !== null);
	let masters = $state.raw<MasterUser[]>([]);
	// The active masters, asked when a selection starts: they may have changed.
	$effect(() => {
		if (!anySelected || !canAssignMaster) return;
		let current = true;
		listMasters().then(
			(items) => {
				if (current) masters = items.filter((m) => m.active);
			},
			() => {
				// Without it «Снять мастера» stays.
			}
		);
		return () => {
			current = false;
		};
	});
	async function bulk(change: BulkChange, items = selectedOrders) {
		if (selectionLocked || items.length === 0) return;
		const selection = selected;
		bulkBusy = true;
		try {
			const r = await performBulk(items, change, {
				statusName: (id) => app.statusById(id)?.name ?? '',
				canClearIssuedAt: app.can('order_dates_edit'),
				isIssued: (id) => app.statusById(id)?.kind === 'issued'
			});
			// Смена фильтра за время записи уже сняла выделение в новой выборке.
			if (selected !== selection) return;
			selected = new Set(r.failed.map((f) => f.id));
			if (change.kind === 'status' && change.requests && r.failed.length) list.refresh();
		} finally {
			bulkBusy = false;
		}
	}
	const canDeleteSelected = $derived(
		anySelected && selectedOrders.length === selected.size && selectedOrders.every(canDeleteOrder)
	);
	let deleteItems = $state.raw<OrderListItem[]>([]);
	async function openDelete() {
		if (!canDeleteSelected || selectionLocked) return;
		// Панель может содержать ещё не сохранённые правки выбранной строки.
		if (orderPanel.id !== null && selected.has(orderPanel.id)) {
			bulkBusy = true;
			try {
				if (!(await orderPanel.close())) return;
			} finally {
				bulkBusy = false;
			}
		}
		if (!canDeleteSelected) return;
		deleteItems = selectedOrders;
		deleteOpen = true;
	}
	async function prepareDelete(current: () => boolean) {
		try {
			return await prepareSelectedDelete(deleteItems, current);
		} catch (e) {
			if (current()) list.refresh();
			throw e;
		}
	}
	function deletionResult({ done, failed }: BulkResult) {
		list.refresh();
		if (deleteItems.length === 1 && failed[0]) throw failed[0].error;
		selected = new Set(failed.map((f) => f.id));
		deleteOpen = false;
		const d = ru.order.deletion;
		if (done[0]) {
			toast.show({
				message:
					done.length === 1
						? d.deleted(done[0].id)
						: d.bulkDeleted(countLabel(done.length, t.forms))
			});
		}
		if (failed.length) toast.show({ message: failureText(failed, d.bulkFailed), tone: 'danger' });
	}

	// «Печать ▾» of the selection: a batch to the printer (one at a time, «Остановить» ends it after the
	// order being sent) or one PDF.
	async function printSelected(kind: DocumentKind) {
		const orders = selectedOrders;
		if (selectionLocked || orders.length === 0) return;
		const active = sessionGuard();
		const result = await printBatch(
			kind,
			orders.map((o) => ({ id: o.id, number: ru.order.title(o.id) }))
		);
		if (active()) showBatchResult(result);
	}
	async function savePdfSelected(kind: DocumentKind) {
		const orders = selectedOrders;
		if (selectionLocked || orders.length === 0) return;
		const active = sessionGuard();
		bulkBusy = true;
		try {
			await savePdfBatch(
				kind,
				orders.map((o) => o.id)
			);
		} catch (e) {
			if (active()) toast.show({ message: errorMessage(e), tone: 'danger' });
		} finally {
			if (active()) bulkBusy = false;
		}
	}
	/** An issued status asks first whether to stamp the issue date. */
	let issuedTo = $state.raw<Status | null>(null);
	let issuedOpen = $state(false);
	let issuedItems = $state.raw<OrderListItem[]>([]);
	function bulkStatus(s: Status) {
		if (s.kind !== 'issued') return void bulk({ kind: 'status', statusId: s.id });
		issuedItems = selectedOrders;
		issuedTo = s;
		issuedOpen = true;
	}
	const statusItems = $derived<MenuItem[]>(
		app.statuses
			.filter((s) => !s.archived && !s.warranty_intake)
			.map((s) => ({ label: s.name, onselect: () => bulkStatus(s) }))
	);
	const masterItems = $derived<MenuItem[]>([
		...masters.map((m) => ({
			label: m.display_name,
			onselect: () => void bulk({ kind: 'master', masterId: m.id, name: m.display_name })
		})),
		...(masters.length > 0 ? [{ separator: true as const }] : []),
		{
			label: ru.bulk.clearMaster,
			onselect: () => void bulk({ kind: 'master', masterId: null, name: '' })
		}
	]);
	const FLAGS = [
		{ flag: 'need_call', label: ru.flags.needCall },
		{ flag: 'need_parts', label: ru.flags.needParts }
	] as const;
	const markItems: MenuItem[] = FLAGS.flatMap(({ flag, label }) => [
		{
			label: ru.bulk.markOn(label),
			onselect: () => void bulk({ kind: 'flag', flag, value: true })
		},
		{
			label: ru.bulk.markOff(label),
			onselect: () => void bulk({ kind: 'flag', flag, value: false })
		}
	]);

	// The order open in the panel is the table's current row while it is in the list.
	let activeId = $state<RowId | null>(null);
	$effect(() => {
		const id = orderPanel.id;
		if (id !== null) untrack(() => (activeId = id));
	});
	function openOrder(id: number, warranty = false) {
		// The panel stays on its order when the edits there cannot be saved: so does the cursor.
		void orderPanel
			.open(id, { warranty, neighbors: () => list.rows.map((r) => r.id) })
			.then((ok) => {
				if (!ok && orderPanel.id !== null) activeId = orderPanel.id;
			});
	}

	const pointName = (id: number | null) =>
		id === null ? '' : (app.points.find((p) => p.id === id)?.name ?? '');
	const orderId = (o: OrderListItem) => o.id;
	function contextMenu(order: OrderListItem, column?: string) {
		const context = orderMenu(order, column, {
			masters: allMasters,
			pointName,
			neighbors: () => list.rows.map((r) => r.id),
			refresh: () => list.refresh(),
			locked: () => selectionLocked
		});
		if (!display.phone) return context;
		return {
			...context,
			valid: () =>
				sameValue(
					list.rows.find((row) => row.id === order.id),
					order
				) && context.valid?.() !== false
		};
	}
	const showNumbers = $derived(
		!!view.query.trim() && list.rows.some((o) => o.partner_order_number)
	);
	const columns = $derived(
		orderColumns({
			showPartnerNumbers: showNumbers,
			permissions: app.me.permissions,
			detailCell,
			cells: {
				id: numberCell,
				received: receivedCell,
				client: clientCell,
				device: deviceCell,
				malfunction: malfunctionCell,
				status: statusCell,
				receiver: receiverCell,
				master: masterCell,
				issuer: issuerCell,
				amount: amountCell,
				flags: flagsCell,
				phone: phoneCell,
				type: typeCell,
				serial: serialCell,
				point: pointCell,
				issued: issuedCell,
				prepayment: prepaymentCell,
				paid: paidCell,
				remaining: remainingCell,
				barcode: barcodeCell
			}
		})
	);
</script>

{#snippet numberBadges(o: OrderListItem)}
	{#each orderNumberBadges(o, view.query) as badge (badge.tone)}
		<Badge tone={badge.tone}
			><span class="number-badge" title={badge.text}>{badge.text}</span></Badge
		>
	{/each}
{/snippet}
{#snippet numberCell(o: OrderListItem)}
	{#if showNumbers}
		<span class="order-numbers">{o.id}<span class="marks">{@render numberBadges(o)}</span></span>
	{:else}
		{o.id}
	{/if}
{/snippet}
{#snippet receivedCell(o: OrderListItem)}
	<span title={formatFull(o.received_at)}>{formatRelative(o.received_at, serverClock.now())}</span>
{/snippet}
{#snippet clientCell(o: OrderListItem)}
	{#if o.client_blacklisted}
		<FlagIcons needCall={false} needParts={false} blacklisted focusable={false} />
	{/if}
	<span class="strong">{displayName(o.client_name)}</span>
{/snippet}
{#snippet deviceCell(o: OrderListItem)}<span class="strong">{deviceOf(o)}</span>{/snippet}
{#snippet malfunctionCell(o: OrderListItem)}{o.malfunction}{/snippet}
{#snippet statusCell(o: OrderListItem)}
	{@const s = app.statusById(o.status_id)}
	{#if s?.kind === 'issued' && o.settlement?.kind !== 'buyout' && app.can('orders_edit') && app.can('orders_create')}
		<IconButton
			icon={ShieldCheck}
			size="sm"
			variant="secondary"
			label={ru.order.warrantyCase}
			onclick={() => openOrder(o.id, true)}
		/>
	{/if}
	{#if s}<StatusBadge name={s.name} color={s.color} size="sm" />{/if}
	{#if isOverdueDiagnostics(o, s?.kind, serverClock.now(), app.settings.diagnostics_overdue_days)}
		<span class="clock"
			><Clock size={14} aria-hidden="true" /><VisuallyHidden>{t.longDiagnostics}</VisuallyHidden
			></span
		>
	{/if}
{/snippet}
{#snippet receiverCell(o: OrderListItem)}
	{@const name = handoffName(o.received_by)}
	<span title={name}>{name}</span>
{/snippet}
{#snippet masterCell(o: OrderListItem)}{o.master ? displayName(o.master) : '—'}{/snippet}
{#snippet issuerCell(o: OrderListItem)}
	{@const name = handoffName(o.issued_by)}
	<span title={name}>{name}</span>
{/snippet}
{#snippet amountCell(o: OrderListItem)}
	{@const amount = orderAmountText(o)}
	{@const label = settlementLabel(o)}
	{#if label}
		<span class="amount" title={label}>{amount}<span>{label}</span></span>
	{:else if o.final_price === null}
		<span class="muted">{amount}</span>
	{:else}
		{amount}
	{/if}
{/snippet}
{#snippet flagsCell(o: OrderListItem)}
	<FlagIcons needCall={o.need_call} needParts={o.need_parts} focusable={false} />
{/snippet}
{#snippet phoneCell(o: OrderListItem)}{formatPhone(
		o.client_phone,
		o.client_phone_country
	)}{/snippet}
{#snippet typeCell(o: OrderListItem)}{o.device_type || '—'}{/snippet}
{#snippet serialCell(o: OrderListItem)}{o.serial || '—'}{/snippet}
{#snippet pointCell(o: OrderListItem)}{pointName(o.service_point_id) || '—'}{/snippet}
{#snippet issuedCell(o: OrderListItem)}
	{#if o.issued_at}
		<span title={formatFull(o.issued_at)}>{formatRelative(o.issued_at, serverClock.now())}</span>
	{:else}
		<span class="muted">—</span>
	{/if}
{/snippet}
{#snippet prepaymentCell(o: OrderListItem)}{formatMoney(o.prepayment)}{/snippet}
{#snippet paidCell(o: OrderListItem)}{formatMoney(o.paid)}{/snippet}
{#snippet remainingCell(o: OrderListItem)}
	{@const due = remaining(o, o.paid)}
	{@const label = settlementLabel(o)}
	{#if label}<span title={label}>{label}</span>{:else if due !== null}{formatMoney(due)}{/if}
{/snippet}
{#snippet barcodeCell(o: OrderListItem)}{o.barcode || '—'}{/snippet}
{#snippet detailCell(o: OrderListItem, id: string)}
	{@const text = orderColumnText(id, o, pointName)}
	<span title={text}>{text}</span>
{/snippet}

{#snippet empty()}
	{#if list.error}
		<EmptyState title={t.loadFailed} description={list.error.message}>
			{#snippet actions()}
				<Button size="sm" onclick={() => list.load(query)}>{ru.common.retry}</Button>
			{/snippet}
		</EmptyState>
	{:else if !anyOrders && !filtered}
		<EmptyState title={t.empty} description={t.emptyHint} />
	{:else if filtered}
		<EmptyState title={t.nothingFound} description={t.nothingFoundHint}>
			{#snippet actions()}
				<Button size="sm" onclick={() => change(resetFilters)}>{t.resetFilters}</Button>
			{/snippet}
		</EmptyState>
	{:else}
		<EmptyState title={t.nothingFound} />
	{/if}
{/snippet}

{#snippet bulkMenu(items: MenuItem[], label: string, text: string)}
	<DropdownMenu {items} {label}>
		{#snippet trigger(props)}
			<Button
				{...props}
				variant="ghost"
				size="sm"
				iconEnd={ChevronDown}
				busy={bulkBusy}
				disabled={bulkBusy}>{text}</Button
			>
		{/snippet}
	</DropdownMenu>
{/snippet}

{#snippet filterField()}
	<div class="filter">
		<ListFilterField {filter} label={t.filter} placeholder={t.filterPlaceholder} />
	</div>
{/snippet}

{#snippet quickFilters()}
	<QuickFilters
		items={quick}
		selected={displayedChips(view)}
		onchange={(chips) => change((v) => withChips(v, chips))}
	/>
{/snippet}

{#snippet filtersMenu()}
	<FiltersMenu
		bind:open={filtersOpen}
		{people}
		fromReport={!!view.handoff}
		compact={display.phone}
		filters={view.filters}
		onapply={(filters) => change((v) => ({ ...v, filters }))}
		onsaveview={(name, filters) => void saveView(name, filters)}
	/>
{/snippet}

<div class="orders" class:phone={display.phone}>
	<h1 class="title">{t.title}</h1>
	{#if display.phone}
		<div class="toolbar">
			{@render filterField()}{@render filtersMenu()}<ExportOrdersButton {query} />
		</div>
		{@render quickFilters()}
	{:else}
		{@render quickFilters()}
		<div class="toolbar">
			{@render filterField()}
			{@render filtersMenu()}
			<ExportOrdersButton {query} />
			<span class="count num" aria-live="polite">
				{#if !list.loading || list.rows.length > 0}{countLabel(list.total, t.forms)}{/if}
			</span>
		</div>
	{/if}
	{#if view.handoffUnavailable}
		<div class="report-notice" role="status">{t.handoffUnavailable}</div>
	{/if}
	{#if applied.length > 0}
		<ul class="applied" aria-label={t.applied}>
			{#if view.handoff}
				<li>
					<Button size="sm" variant="ghost" href={resolve(`reports?${view.handoff.reportSearch}`)}>
						{ru.reports.backToHandoffs}
					</Button>
				</li>
			{/if}
			{#each applied as a (a.id)}
				<li class="chip">
					<span>{a.label}</span>
					<IconButton
						label={t.removeFilter(a.label)}
						icon={X}
						size="sm"
						onclick={() => change((v) => withoutFilter(v, a.id))}
					/>
				</li>
			{/each}
		</ul>
	{/if}

	{#if display.phone}
		<InfiniteList
			items={list.rows}
			key={orderId}
			loading={list.loading}
			onendreached={() => list.loadMore()}
			loadError={list.error?.message}
			onretry={() => list.loadMore()}
			{empty}
		>
			{#snippet item(o)}
				{@const s = app.statusById(o.status_id)}
				<ListCard
					number="№ {o.id}"
					contextMenu={() => contextMenu(o)}
					title={[deviceOf(o), o.malfunction].filter(Boolean).join(' · ')}
					subtitle={[
						o.partner_order_number ? displayName(o.client_name) : shortName(o.client_name),
						settlementLabel(o)
					]
						.filter(Boolean)
						.join(' · ')}
					meta={formatRelative(o.received_at, serverClock.now())}
					status={s ? { name: s.name, color: s.color } : undefined}
					flags={{ needCall: o.need_call, needParts: o.need_parts }}
					active={orderPanel.id === o.id}
					onclick={() => openOrder(o.id)}
				>
					{#snippet details()}
						{#if showNumbers}
							<span class="order-numbers">{@render numberBadges(o)}</span>
						{/if}
						{handoffLabel(t.receiver, o.received_by, o.received_at)}
						· {handoffLabel(t.issuer, o.issued_by, o.issued_at)}
					{/snippet}
				</ListCard>
				{#if s?.kind === 'issued' && o.settlement?.kind !== 'buyout' && app.can('orders_edit') && app.can('orders_create')}
					<Button size="sm" icon={ShieldCheck} onclick={() => openOrder(o.id, true)}
						>{ru.order.warrantyCase}</Button
					>
				{/if}
			{/snippet}
		</InfiniteList>
	{:else}
		<div class="table" class:with-numbers={showNumbers}>
			<DataTable
				viewKey={queryKey}
				rows={list.rows}
				{columns}
				rowId={orderId}
				{contextMenu}
				storageKey={app.me.user_id === null ? 'orders' : `orders.${app.me.user_id}`}
				fallbackStorageKey="orders"
				visibleColumns={view.columns}
				oncolumnschange={(columns) => change((v) => ({ ...v, columns }))}
				ariaLabel={t.title}
				sort={view.sort}
				onsortchange={(sort) => change((v) => ({ ...v, sort }))}
				selectable
				{selectionLocked}
				bind:selected
				bind:activeId
				onopen={(o) => openOrder(o.id)}
				loading={list.loading}
				onendreached={() => list.loadMore()}
				loadError={list.error?.message}
				onretry={() => list.loadMore()}
				{empty}
			/>
			<div class="selection">
				<SelectionBar
					count={selected.size}
					locked={selectionLocked}
					onclear={() => (selected = new Set())}
				>
					{#if canEdit && !printProgress}
						{@render bulkMenu(statusItems, ru.bulk.changeStatus, ru.bulk.status)}
						{#if canAssignMaster}
							{@render bulkMenu(masterItems, ru.bulk.changeMaster, ru.bulk.master)}
						{/if}
						{@render bulkMenu(markItems, ru.bulk.changeMarks, ru.bulk.marks)}
					{/if}
					<BulkPrintMenu
						hasBuyout={selectedOrders.some((o) => o.settlement?.kind === 'buyout')}
						count={selected.size}
						progress={printProgress}
						busy={bulkBusy}
						onprint={(kind) => void printSelected(kind)}
						onsave={(kind) => void savePdfSelected(kind)}
						onstop={stopBatch}
					/>
					{#if canDeleteSelected && !printProgress}
						<DeleteOrderButton compact disabled={bulkBusy} onclick={openDelete} />
					{/if}
				</SelectionBar>
			</div>
		</div>
	{/if}
</div>

{#if deleteOpen}
	<DeleteOrderDialog
		bind:open={deleteOpen}
		items={deleteItems}
		prepare={prepareDelete}
		onresult={deletionResult}
	/>
{/if}

<BulkIssuedDateDialog
	bind:open={issuedOpen}
	status={issuedTo?.name ?? ''}
	items={issuedItems}
	onopen={openOrder}
	canCash={app.can('cash')}
	isIssued={(statusId) => app.statusById(statusId)?.kind === 'issued'}
	onchoose={(stamp, requests) => {
		if (issuedTo)
			void bulk({ kind: 'status', statusId: issuedTo.id, stamp, requests }, issuedItems);
	}}
/>

<style>
	.orders {
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		height: 100%;
		padding: var(--space-4);
	}
	.with-numbers :global([role='gridcell']:not(.check)),
	.with-numbers :global(.hcell > .text),
	.with-numbers :global(.hcell > .sort) {
		padding-inline: var(--space-1-5);
	}
	.order-numbers {
		display: inline-flex;
		max-width: 100%;
		align-items: center;
		gap: var(--space-1);
		vertical-align: middle;
	}
	.marks {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		min-width: 0;
	}
	.marks :global(.badge) {
		max-width: 100%;
		box-sizing: border-box;
	}
	.marks :global(.badge:not(:only-child)) {
		height: auto;
		line-height: var(--leading-tight);
	}
	.order-numbers :global(.badge) {
		min-width: 0;
	}
	.number-badge {
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.phone .order-numbers {
		display: flex;
		flex-wrap: wrap;
	}
	.phone .number-badge {
		white-space: normal;
		overflow-wrap: anywhere;
	}
	.phone .order-numbers :global(.badge) {
		height: auto;
		min-height: 1.25rem;
	}
	.orders.phone {
		height: auto;
		min-height: 100%;
		padding: var(--space-3);
	}
	/* The heading is for screen readers and the window title; the screen shows the list itself. */
	.title {
		position: absolute;
		width: 1px;
		height: 1px;
		margin: -1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	.toolbar {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.filter {
		flex: 1;
		min-width: 0;
		max-width: 36rem;
	}
	.phone .filter {
		max-width: none;
	}
	.count {
		flex: none;
		margin-left: auto;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.report-notice {
		color: var(--warning-text);
		font-size: var(--text-sm);
	}
	.applied {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1-5);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.chip {
		display: inline-flex;
		max-width: 100%;
		box-sizing: border-box;
		overflow-wrap: anywhere;
		align-items: center;
		gap: var(--space-0-5);
		padding-left: var(--space-3);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-full);
		background: var(--surface-2);
		color: var(--text);
		font-size: var(--text-sm);
	}
	.table {
		position: relative;
		flex: 1;
		min-height: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		overflow: hidden;
	}
	.selection {
		position: absolute;
		bottom: var(--space-3);
		left: 50%;
		z-index: var(--z-sticky);
		width: max-content;
		max-width: calc(100% - 2 * var(--space-3));
		transform: translateX(-50%);
	}
	.strong {
		font-weight: 500;
	}
	.amount {
		display: grid;
		line-height: var(--leading-tight);
		font-size: var(--text-sm);
	}
	.amount > span {
		color: var(--accent-text);
		font-size: var(--text-xs);
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.muted {
		color: var(--text-3);
	}
	.clock {
		display: inline-flex;
		margin-left: var(--space-1);
		vertical-align: middle;
		color: var(--warning-text);
	}
</style>
