<!-- «Склад» (decision 18): the tabs «Список» / «Карта», the filter, «Все» / «Докупить», the table (cards on a
     phone) and the panel of a position; on the map the racks and the panel of a cell. The view, the position
     and the cell open live in the address: view.ts reads and writes them.
     While the stock of MyWork 2 kept by a past import waits to be transferred, a notice above the list and the
     add dialog say that the first position closes the transfer (decision 17). -->
<script lang="ts">
	import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import Warehouse from '@lucide/svelte/icons/warehouse';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { StockItem } from '$api/StockItem';
	import { errorReason } from '#lib/api/client.js';
	import { listStock, restoreStockItem } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { createListFilter } from '#lib/app/list-filter.svelte.js';
	import { countLabel, formatMoney } from '#lib/format/index.js';
	import { formatFull } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { stockColumns } from '#lib/stock/columns.js';
	import { createLegacyStock } from '#lib/stock/legacy.svelte.js';
	import LegacyStockNotice from '#lib/stock/LegacyStockNotice.svelte';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { createStockList } from '#lib/stock/list.svelte.js';
	import { cellParam } from '#lib/stock/map/racks.js';
	import StockMap from '#lib/stock/map/StockMap.svelte';
	import { placeCodes } from '#lib/stock/places.js';
	import StockAddDialog from '#lib/stock/StockAddDialog.svelte';
	import StockPanel from '#lib/stock/StockPanel.svelte';
	import { stockCount } from '#lib/stock/summary.svelte.js';
	import {
		defaultStockView,
		openStockCell,
		openStockItemId,
		shownStockChips,
		stockSearch,
		stockViewFromSearch,
		stockViewToQuery,
		withStockChips,
		withStockQuery,
		type StockView
	} from '#lib/stock/view.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import FilterChips from '#lib/ui/FilterChips.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import InfiniteList from '#lib/ui/InfiniteList.svelte';
	import Kbd from '#lib/ui/Kbd.svelte';
	import Tabs from '#lib/ui/Tabs.svelte';
	import ListCard from '#lib/ui/ListCard.svelte';
	import DataTable from '#lib/ui/table/DataTable.svelte';
	import type { RowId } from '#lib/ui/table/types.js';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const t = ru.stock;

	const canView = $derived(app.can('stock_view'));
	const canCreate = $derived(app.can('stock_create'));
	const canRestore = $derived(app.can('stock_delete'));
	const canMigrate = $derived(app.can('settings_manage') && app.can('users_manage'));
	const view = $derived.by(() => {
		const next = stockViewFromSearch(page.url.searchParams);
		if (!canRestore) next.deleted = false;
		return next;
	});
	const openId = $derived(openStockItemId(page.url.searchParams));
	const openCell = $derived.by(() => {
		const c = openStockCell(page.url.searchParams);
		return c ? cellParam(c.rack_id, c.shelf, c.cell) : null;
	});

	// The list filter: its text is ahead of the address while the user types.
	const filter = createListFilter({
		query: () => view.query,
		send: (value) => navigate(withStockQuery(view, value), openId, true)
	});

	/**
	 * The view, the position and the cell open go to the address; focus and scroll stay where they are.
	 * The cell stays with the map unless the caller names another.
	 */
	function navigate(
		next: StockView,
		itemId: number | null,
		replace: boolean,
		cell: string | null = next.map ? openCell : null
	) {
		const search = stockSearch(next, itemId, cell);
		if (search === stockSearch(view, openId, openCell)) return;
		void goto(search ? resolve(`stock?${search}`) : resolve('stock'), { replace, reset: false });
	}
	/** A chip, a column: a new entry of the history, with the text as typed. */
	function change(fn: (v: StockView) => StockView) {
		filter.cancel();
		navigate(fn({ ...view, query: filter.text }), openId, false);
	}

	// The rows: a new view loads anew. Without the right to see the stock nothing is asked.
	// The code of a rack or a cell the server took the text for («Место B-2-4»); `null`: it is only text.
	let recognised = $state<string | null>(null);
	const active = createStockList(async (q, signal) => {
		const page = await listStock(q, signal);
		if (!signal?.aborted) recognised = page.place;
		return page;
	});
	// При смене вкладки старые строки не должны получить действие другой вкладки.
	const archive = createStockList();
	const list = $derived(view.deleted ? archive : active);
	const query = $derived(stockViewToQuery(view));
	const queryKey = $derived(JSON.stringify(query));
	// Открытие панели и ввод фильтра меняют адрес, но список остаётся на экране.
	// Завершаем подписку и отменяем запросы только при уходе из списка.
	const showingList = $derived(canView && !view.map);
	$effect(() => {
		void queryKey;
		if (!showingList) return;
		untrack(() => list.load(query));
	});
	$effect(() => {
		if (!showingList) return;
		const current = list;
		const stop = watchListChanges('stock', () => current.refresh());
		return () => {
			stop();
			current.dispose();
		};
	});
	// A page more that failed keeps the rows; the toast offers to ask again.
	$effect(() => {
		const e = list.error;
		if (e && untrack(() => list.rows.length > 0)) {
			toast.show({
				message: `${t.loadFailed}: ${e.message}`,
				tone: 'danger',
				action: { label: ru.common.retry, run: () => list.loadMore() }
			});
		}
	});
	const filtered = $derived(view.query.trim() !== '' || view.restock);

	// The stock of MyWork 2 that a past import kept as it was: asked once here and after a position is added.
	const legacy = createLegacyStock();
	$effect(() => {
		if (canView) untrack(() => legacy.refresh());
	});

	// The position open: the address says which; the cursor follows it.
	let activeId = $state<RowId | null>(null);
	$effect(() => {
		const id = openId;
		if (id !== null) untrack(() => (activeId = id));
	});
	function openItem(id: number | null) {
		if (id === openId) return;
		filter.cancel();
		navigate({ ...view, query: filter.text }, id, true);
	}
	let restoring = $state.raw<StockItem | null>(null);

	function selectItem(item: StockItem) {
		if (view.deleted) restoring = item;
		else openItem(item.id);
	}

	async function restore() {
		const item = restoring;
		if (!item) return;
		try {
			await restoreStockItem(item.id, item.version);
			stockCount.refresh();
			toast.show({ message: t.restored, tone: 'success' });
		} catch (e) {
			toast.show({ message: t.restoreFailed(errorReason(e)), tone: 'danger' });
		}
		if (view.deleted) archive.load(query);
	}

	let adding = $state(false);
	function created(item: StockItem) {
		legacy.refresh();
		list.load(query);
		filter.cancel();
		navigate({ ...view, query: filter.text, map: false }, item.id, false);
	}

	/** The tabs: the other view starts with no position and no cell open. */
	const tab = $derived(view.map ? 'map' : view.deleted ? 'deleted' : 'list');
	function showTab(value: string) {
		if (tab === value) return;
		filter.cancel();
		navigate(
			{
				...view,
				query: filter.text,
				map: value === 'map',
				deleted: value === 'deleted',
				restock: value === 'deleted' ? false : view.restock
			},
			null,
			false
		);
	}

	/** A position of a cell opens in «Список», in its panel. */
	function openFromMap(id: number) {
		filter.cancel();
		navigate({ ...view, query: filter.text, map: false }, id, false);
	}
	const mapQuery = $derived({
		query: view.query.trim() || undefined,
		restock: view.restock ? true : undefined,
		as_text: view.asText ? true : undefined
	});

	const itemId = (s: StockItem) => s.id;
	const COLUMNS = $derived(
		stockColumns({
			cells: {
				id: idCell,
				name: nameCell,
				quantity: quantityCell,
				place: placeCell,
				price: priceCell,
				restock: restockCell,
				part_type: partTypeCell,
				device_type: deviceTypeCell,
				brand: brandCell,
				model: modelCell,
				color: colorCell
			}
		})
	);
	const dash = (v: string) => v || '—';
</script>

{#snippet idCell(s: StockItem)}<span class="num">{s.id}</span>{/snippet}
{#snippet nameCell(s: StockItem)}<span class="strong">{s.display_name}</span>{/snippet}
{#snippet quantityCell(s: StockItem)}
	<span class="quantity">
		<span class="num">{s.quantity}</span>
		{#if s.needs_restock}<Badge tone="warning">{t.restockBadge}</Badge>{/if}
	</span>
{/snippet}
{#snippet placeCell(s: StockItem)}<span class="num">{dash(placeCodes(s.places))}</span>{/snippet}
{#snippet priceCell(s: StockItem)}<span class="num">{formatMoney(s.price)}</span>{/snippet}
{#snippet restockCell(s: StockItem)}
	<span class="num">{s.restock_threshold > 0 ? s.restock_threshold : '—'}</span>
{/snippet}
{#snippet partTypeCell(s: StockItem)}{dash(s.part_type)}{/snippet}
{#snippet deviceTypeCell(s: StockItem)}{dash(s.device_type)}{/snippet}
{#snippet brandCell(s: StockItem)}{dash(s.brand)}{/snippet}
{#snippet modelCell(s: StockItem)}{dash(s.model)}{/snippet}
{#snippet colorCell(s: StockItem)}{dash(s.color)}{/snippet}

{#snippet empty()}
	{#if list.error}
		<EmptyState title={t.loadFailed} description={list.error.message}>
			{#snippet actions()}
				<Button size="sm" onclick={() => list.load(query)}>{ru.common.retry}</Button>
			{/snippet}
		</EmptyState>
	{:else if view.restock && view.query.trim() === ''}
		<EmptyState title={t.noRestock} description={t.noRestockHint} />
	{:else if filtered}
		<EmptyState title={t.nothingFound} description={t.nothingFoundHint}>
			{#snippet actions()}
				<Button
					size="sm"
					onclick={() => {
						filter.text = '';
						change(() => ({
							...defaultStockView(),
							deleted: view.deleted,
							sort: { ...view.sort }
						}));
					}}>{t.resetFilter}</Button
				>
			{/snippet}
		</EmptyState>
	{:else if view.deleted}
		<EmptyState title={t.archiveEmpty} />
	{:else}
		<EmptyState title={t.empty} description={canCreate ? t.emptyHint : undefined} />
	{/if}
{/snippet}

{#snippet filterField()}
	<div class="filter">
		<TextInput
			type="search"
			ariaLabel={t.filter}
			placeholder={t.filterPlaceholder}
			autocomplete="off"
			bind:value={filter.text}
			bind:ref={filter.ref}
			focusShortcut={workspaceKeys.value.filter}
			oninput={filter.typed}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
			{#snippet suffix()}<Kbd shortcut={workspaceKeys.value.filter} />{/snippet}
		</TextInput>
	</div>
{/snippet}

{#snippet chips()}
	<div class="chips">
		<FilterChips
			label={t.chips}
			items={[
				{ id: 'all', label: t.all },
				{ id: 'restock', label: t.restock }
			]}
			bind:selected={() => shownStockChips(view), (next) => change((v) => withStockChips(v, next))}
		/>
		<HelpHint title={t.restock} text={ru.help.stock.restock} />
	</div>
{/snippet}

{#snippet tabs()}
	<Tabs
		items={[
			{ value: 'list', label: t.map.list },
			{ value: 'map', label: t.map.map },
			...(canRestore ? [{ value: 'deleted', label: t.archive }] : [])
		]}
		bind:value={() => tab, showTab}
	/>
{/snippet}

{#snippet addButton()}
	{#if canCreate && tab === 'list'}
		<Button variant="primary" icon={Plus} onclick={() => (adding = true)}>{t.add}</Button>
	{/if}
{/snippet}

<svelte:head><title>{t.title}</title></svelte:head>

{#if !canView}
	<div class="stock">
		<h1 class="title">{t.title}</h1>
		<EmptyState icon={Warehouse} title={t.noAccess} description={t.noAccessHint} />
	</div>
{:else}
	<div class="stock" class:phone={display.phone}>
		<h1 class="title">{t.title}</h1>
		{@render tabs()}
		{#if display.phone}
			<div class="toolbar">{@render filterField()}</div>
			{#if !view.deleted}{@render chips()}{/if}
			{#if tab === 'list'}<div class="toolbar">{@render addButton()}</div>{/if}
		{:else}
			<div class="toolbar">
				{@render filterField()}
				{#if !view.deleted}{@render chips()}{/if}
				<span class="count num" aria-live="polite">
					{#if !view.map && (!list.loading || list.rows.length > 0)}{countLabel(
							list.total,
							t.forms
						)}{/if}
				</span>
				{@render addButton()}
			</div>
		{/if}
		{#if view.deleted}
			<p class="recognised">{t.archiveHint}</p>
		{:else if !view.map && recognised !== null && !view.asText}
			<p class="recognised">
				<span>{t.places.placeLine(recognised)}</span>
				<Button size="sm" variant="ghost" onclick={() => change((v) => ({ ...v, asText: true }))}
					>{t.places.textSearch}</Button
				>
			</p>
		{/if}
		{#if legacy.pending}<LegacyStockNotice {canMigrate} />{/if}

		{#if view.map}
			<StockMap
				query={mapQuery}
				point={view.point}
				cell={openStockCell(page.url.searchParams)}
				canEdit={app.can('stock_edit')}
				onpoint={(point) => change((v) => ({ ...v, point }))}
				oncell={(code) => navigate({ ...view, query: filter.text }, null, true, code)}
				onopenitem={openFromMap}
			/>
		{:else if display.phone}
			<InfiniteList
				items={list.rows}
				key={itemId}
				loading={list.loading}
				onendreached={() => list.loadMore()}
				{empty}
			>
				{#snippet item(s)}
					<ListCard
						number={s.display_name}
						title={t.pieces(s.quantity)}
						subtitle={formatMoney(s.price)}
						meta={placeCodes(s.places) || undefined}
						status={s.needs_restock ? { name: t.restockBadge, color: 'orange' } : undefined}
						active={openId === s.id}
						onclick={() => selectItem(s)}
					/>
				{/snippet}
			</InfiniteList>
		{:else}
			<div class="table">
				<DataTable
					rows={list.rows}
					columns={COLUMNS}
					rowId={itemId}
					storageKey="stock"
					ariaLabel={t.title}
					sort={view.sort}
					onsortchange={(sort) => change((v) => ({ ...v, sort }))}
					bind:activeId
					onopen={selectItem}
					loading={list.loading}
					onendreached={() => list.loadMore()}
					{empty}
				/>
			</div>
		{/if}
	</div>

	<StockPanel
		itemId={tab === 'list' ? openId : null}
		onclose={() => openItem(null)}
		onchanged={(item) => list.update(item.id, () => item)}
		ondeleted={() => list.load(query)}
	/>
	{#if view.deleted}
		<ConfirmDialog
			bind:open={() => restoring !== null, (v) => !v && (restoring = null)}
			title={t.restoreTitle}
			description={restoring
				? t.restoreText(
						restoring.display_name,
						restoring.id,
						restoring.quantity,
						formatFull(restoring.updated_at)
					)
				: ''}
			confirmLabel={t.restore}
			tone="primary"
			onconfirm={restore}
		/>
	{/if}
	{#if canCreate}
		<StockAddDialog bind:open={adding} legacyPending={legacy.pending} oncreated={created} />
	{/if}
{/if}

<style>
	.stock {
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		height: 100%;
		padding: var(--space-4);
	}
	.stock.phone {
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
		gap: var(--space-3);
	}
	.filter {
		flex: 1;
		min-width: 0;
		max-width: 36rem;
	}
	.chips {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		min-width: 0;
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
	.table {
		position: relative;
		flex: 1;
		min-height: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		overflow: hidden;
	}
	.recognised {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.strong {
		font-weight: 500;
	}
	.quantity {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
	}
</style>
