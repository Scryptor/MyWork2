<!-- «Склад» (decision 18): the tabs «Список» / «Карта», the filter, «Все» / «Докупить», the table (cards on a
     phone) and the panel of a position; on the map the racks and the panel of a cell. The view, the position
     and the cell open live in the address: view.ts reads and writes them.
     While the stock of MyWork 2 kept by a past import waits to be transferred, a notice above the list and the
     add dialog say that the first position closes the transfer (decision 17). -->
<script lang="ts">
	import { display } from '#lib/design/prefs.svelte.js';
	import { readStorage, writeStorage } from '#lib/design/storage.js';
	import FileInput from '@lucide/svelte/icons/file-input';
	import BookOpen from '@lucide/svelte/icons/book-open';
	import FolderTree from '@lucide/svelte/icons/folder-tree';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import X from '@lucide/svelte/icons/x';
	import Plus from '@lucide/svelte/icons/plus';
	import Warehouse from '@lucide/svelte/icons/warehouse';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { NewStockItem } from '$api/NewStockItem';
	import type { StockOffer } from '$api/StockOffer';
	import type { StockItem } from '$api/StockItem';
	import type { StockCategories } from '$api/StockCategories';
	import { errorReason } from '#lib/api/client.js';
	import { listStock, restoreStockItem, stockCategories } from '#lib/api/stock.js';
	import { categoryPath } from '#lib/stock/categories.js';
	import { categoryText } from '#lib/stock/category-text.js';
	import StockCategoryTree from '#lib/stock/StockCategoryTree.svelte';
	import StockDistributionDialog from '#lib/stock/StockDistributionDialog.svelte';
	import { app } from '#lib/app/context.svelte.js';
	import { onSessionReset } from '#lib/app/session-reset.js';
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { deletedStockMenu, stockMenu, type StockSection } from '#lib/context-menu/stock.js';
	import { canUseThermal } from '#lib/labels/routing.svelte.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import { openStockLabel } from '#lib/print/print.svelte.js';
	import { toastPageFailure } from '#lib/app/page-failure.svelte.js';
	import { createListFilter } from '#lib/app/list-filter.svelte.js';
	import { countLabel, formatMoney } from '#lib/format/index.js';
	import { formatFull } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { stockColumns } from '#lib/stock/columns.js';
	import { copyStockDraft } from '#lib/stock/entry.js';
	import { createLegacyStock } from '#lib/stock/legacy.svelte.js';
	import LegacyStockNotice from '#lib/stock/LegacyStockNotice.svelte';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { createStockList } from '#lib/stock/list.svelte.js';
	import { cellParam, NO_POINT } from '#lib/stock/map/racks.js';
	import StockMap from '#lib/stock/map/StockMap.svelte';
	import { pointFilterText, stockInView } from '#lib/stock/stock-points.js';
	import StockPointAssignmentDialog from '#lib/stock/StockPointAssignmentDialog.svelte';
	import StockAddDialog from '#lib/stock/StockAddDialog.svelte';
	import StockCatalogSheet from '#lib/stock/catalog/StockCatalogSheet.svelte';
	import StockLoadSheet from '#lib/stock/load/StockLoadSheet.svelte';
	import StockPanel from '#lib/stock/StockPanel.svelte';
	import { stockCount } from '#lib/stock/summary.svelte.js';
	import {
		defaultStockView,
		openStockCell,
		openStockItemId,
		shownStockChips,
		stockSearch,
		stockMapQuery,
		stockViewFromSearch,
		stockViewToQuery,
		withStockChips,
		withStockQuery,
		type StockView
	} from '#lib/stock/view.js';
	import { searchDevice } from '#lib/stock/compatibility.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import DropdownMenu from '#lib/ui/DropdownMenu.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import FilterChips from '#lib/ui/FilterChips.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import InfiniteList from '#lib/ui/InfiniteList.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Tabs from '#lib/ui/Tabs.svelte';
	import ListCard from '#lib/ui/ListCard.svelte';
	import DataTable from '#lib/ui/table/DataTable.svelte';
	import type { RowId } from '#lib/ui/table/types.js';
	import ListFilterField from '#lib/app/ListFilterField.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const t = ru.stock;

	const canView = $derived(app.can('stock_view'));
	const canEdit = $derived(app.can('stock_edit'));
	const canCreate = $derived(app.can('stock_create'));
	const canRestore = $derived(app.can('stock_delete'));
	const canMigrate = $derived(app.can('settings_manage') && app.can('users_manage'));
	const view = $derived.by(() => {
		const next = stockViewFromSearch(page.url.searchParams);
		if (!canRestore) next.deleted = false;
		return next;
	});
	const openId = $derived(openStockItemId(page.url.searchParams));
	const collapseKey = 'mw.stock.categories.collapsed';
	let collapsed = $state(readStorage(collapseKey) === '1');
	let categorySheet = $state(false);
	let distributing = $state(false);
	let assigning = $state(false);
	const pointOptions = $derived([
		{ value: 'all', label: pointFilterText.all },
		...app.points.map((p) => ({
			value: String(p.id),
			label: p.archived ? ru.order.pointArchived(p.name) : p.name
		})),
		{ value: NO_POINT, label: t.map.noPoint }
	]);
	const preferredPoint = $derived(
		view.point === NO_POINT ? null : app.activePoints.find((p) => p.id === view.point)?.id
	);
	const canAssign = $derived(
		canEdit &&
			!view.map &&
			!view.deleted &&
			view.point === NO_POINT &&
			view.availability !== 'empty' &&
			app.activePoints.length > 0
	);
	let tree = $state.raw<StockCategories | null>(null);
	let treeFailed = $state(false);
	let mapRevision = $state(0);
	let currentTree: AbortController | undefined;
	const wide = $derived(display.value.band === 'xl');
	const docked = $derived(wide && !collapsed && !view.deleted && tree !== null);
	$effect(() => {
		if (wide || view.deleted) categorySheet = false;
		if (!canAssign) assigning = false;
	});
	const categories = $derived(tree?.categories ?? []);
	const selectedPath = $derived(
		view.category === null ? categoryText.title : categoryPath(categories, view.category)
	);
	const placeholder = $derived(
		view.category === 0
			? t.noCategorySearch
			: view.category === null
				? t.filterPlaceholder
				: t.inCategory(categories.find((c) => c.id === view.category)?.name ?? selectedPath)
	);

	function showTree(show: boolean) {
		if (!wide) {
			categorySheet = show;
			return;
		}
		collapsed = !show;
		writeStorage(collapseKey, collapsed ? '1' : '0');
	}

	async function loadTree() {
		if (!canView) return;
		currentTree?.abort();
		const controller = new AbortController();
		currentTree = controller;
		try {
			const next = await stockCategories(controller.signal);
			if (controller.signal.aborted) return;
			tree = next;
			treeFailed = false;
		} catch {
			if (!controller.signal.aborted) treeFailed = true;
		}
	}
	// В историю браузера можно вернуться и после удаления ветки.
	$effect(() => {
		const id = view.category;
		if (id && tree && !treeFailed && !tree.categories.some((c) => c.id === id)) {
			untrack(() => navigate({ ...view, category: null, query: filter.text }, openId, true));
		}
	});
	$effect(() => {
		if (!canView) return;
		untrack(() => void loadTree());
		const stop = watchListChanges('stock', () => void loadTree(), 300);
		return () => {
			stop();
			currentTree?.abort();
			tree = null;
		};
	});

	function selectCategory(category: number | null) {
		filter.cancel();
		navigate({ ...view, query: filter.text, category }, null, false, null);
	}
	function selectPoint(point: StockView['point']) {
		filter.cancel();
		navigate({ ...view, query: filter.text, point }, null, false, null);
	}
	function refreshCategories() {
		void loadTree();
		if (view.map) mapRevision++;
		else list.refresh();
	}
	function itemChanged(item: StockItem) {
		// Очередь редактора также сообщает об изменении связи без смены версии позиции.
		catalogSheet?.refresh();
		const previous = list.rows.find((row) => row.id === item.id);
		list.update(item.id, () => item);
		if (previous?.category_id !== item.category_id) refreshCategories();
		else if (view.availability || view.restock || view.point !== null) list.refresh();
	}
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
		if (catalog && catalog !== 'open' && catalog.item !== itemId) catalog = null;
		const search = stockSearch(next, itemId, cell);
		if (search === stockSearch(view, openId, openCell)) return;
		return goto(search ? resolve(`stock?${search}`) : resolve('stock'), { replace, reset: false });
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
		const stop = watchListChanges('stock', () => current.refresh(), 300);
		return () => {
			stop();
			current.dispose();
		};
	});
	toastPageFailure(() => list, t.loadFailed);
	const filtered = $derived(
		view.query.trim() !== '' ||
			view.restock ||
			view.category !== null ||
			view.availability !== null ||
			(!view.deleted && view.point !== null)
	);

	// The stock of MyWork 2 that a past import kept as it was: asked once here and after a position is added.
	const legacy = createLegacyStock();
	$effect(() => {
		if (canView) untrack(() => void legacy.refresh());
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
		return navigate({ ...view, query: filter.text }, id, true);
	}
	let restoring = $state.raw<StockItem | null>(null);
	let deletedInfo = $state.raw<StockItem | null>(null);
	$effect(() => {
		if (!canView || !view.deleted) {
			restoring = null;
			deletedInfo = null;
		}
	});

	function selectItem(item: StockItem) {
		if (view.deleted) restoring = item;
		else openItem(item.id);
	}

	async function restore() {
		const item = restoring;
		if (!item || !view.deleted || !canView || !canRestore) return;
		try {
			await restoreStockItem(item.id, item.version);
			void loadTree();
			stockCount.refresh();
			toast.show({ message: t.restored, tone: 'success' });
		} catch (e) {
			toast.show({ message: t.restoreFailed(errorReason(e)), tone: 'danger' });
		}
		if (view.deleted) archive.load(query);
	}

	let adding = $state(false);
	let importing = $state(false);
	let selectedOffer = $state.raw<StockOffer | null>(null);
	let catalogSheet = $state<StockCatalogSheet>();
	let stockPanel = $state<StockPanel>();
	// Справочник остаётся в памяти при переходе к карточке, включая его собственный
	// поиск и фильтры. Поиск и точка склада по-прежнему живут в адресе.
	let catalog = $state<'open' | { item: number } | null>(null);
	const catalogSupported = $derived(canView && app.stockCatalogSupported);
	$effect(() =>
		onSessionReset(() => {
			restoring = null;
			deletedInfo = null;
			catalog = null;
			importing = false;
			selectedOffer = null;
			sample = null;
			adding = false;
		})
	);

	function addOffer(row: StockOffer) {
		if (!canCreate || row.hidden || row.link.kind !== 'free') return;
		add();
		selectedOffer = row;
	}

	function openCatalogItem(id: number) {
		if (catalog === 'open') catalog = { item: id };
		openItem(id);
	}

	function closeItem() {
		if (catalog && catalog !== 'open') catalog = catalog.item === openId ? 'open' : null;
		openItem(null);
	}

	function showDeleted(id: number) {
		if (!canRestore) return;
		catalog = null;
		filter.cancel();
		navigate({ ...defaultStockView(), deleted: true, query: String(id) }, null, false);
	}
	let sample = $state.raw<{ id: number; seed: NewStockItem } | null>(null);

	function add(item?: StockItem) {
		selectedOffer = null;
		sample = item ? { id: item.id, seed: copyStockDraft(item) } : null;
		adding = true;
	}

	function contextMenu(item: StockItem) {
		if (!canView) return null;
		const sameSession = sessionGuard();
		const previous = openId;
		const source = list;
		const sourcePoint = query.service_point_id;
		const valid = () =>
			sameSession() &&
			source === list &&
			sourcePoint === query.service_point_id &&
			source.rows.includes(item) &&
			!view.map &&
			canView;
		if (view.deleted) {
			if (!canRestore) return null;
			return {
				...deletedStockMenu(
					item,
					() => (deletedInfo = item),
					() => selectItem(item)
				),
				valid: () => valid() && canRestore
			};
		}
		async function open(section?: StockSection) {
			if (previous !== null && previous !== item.id && !(await stockPanel?.leave())) return;
			if (!valid() || openId !== previous) return;
			await openItem(item.id);
			if (section && sameSession() && openId === item.id && tab === 'list')
				stockPanel?.runAction(item.id, section, sourcePoint);
		}
		const menu = stockMenu(item, {
			point: view.point,
			points: app.points,
			canEdit,
			catalogSupported,
			open,
			duplicate: canCreate
				? () => (openId === item.id ? stockPanel?.runAction(item.id, 'duplicate') : add(item))
				: undefined,
			label: canUseThermal()
				? () =>
						openId === item.id ? stockPanel?.runAction(item.id, 'label') : openStockLabel(item.id)
				: undefined,
			map: (place) => {
				filter.cancel();
				return navigate(
					{ ...view, query: filter.text, map: true, availability: null },
					null,
					false,
					cellParam(place.rack_id, place.shelf, place.cell)
				);
			}
		});
		return { ...menu, valid };
	}

	function refreshStock() {
		catalogSheet?.refresh();
		void legacy.refresh();
		void loadTree();
		list.refresh();
		stockCount.refresh();
	}

	function showAll() {
		filter.cancel();
		filter.text = '';
		catalog = null;
		navigate({ ...defaultStockView(), sort: view.sort }, null, false);
	}

	function created(item: { id: number }, again: boolean) {
		refreshStock();
		if (again) return;
		if (catalog === 'open') catalog = { item: item.id };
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
	const mapQuery = $derived(stockMapQuery(view));

	const itemId = (s: StockItem) => s.id;
	// У строки одна разбивка для трёх столбцов, но вычисляем её только в видимой части списка.
	const rowInfo = $derived.by(() => {
		const point = view.deleted ? null : view.point;
		const points = app.points;
		const cache = new WeakMap<StockItem, ReturnType<typeof stockInView>>();
		return (item: StockItem) => {
			const cached = cache.get(item);
			if (cached) return cached;
			const value = stockInView(item, point, points);
			cache.set(item, value);
			return value;
		};
	});
	const COLUMNS = $derived(
		stockColumns({
			withCategories: docked,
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
{#snippet nameCell(s: StockItem)}
	{@const match = searchDevice(s, view.query)}
	<span class="strong" title={match ? s.display_name + ' · ' + match : undefined}
		>{s.display_name}{#if match}
			<span class="match">· {match}</span>{/if}</span
	>
{/snippet}
{#snippet quantityCell(s: StockItem)}
	{@const info = rowInfo(s)}
	<span class="quantity" title={info.details || undefined}>
		<span class="num"
			>{info.elsewhere ? pointFilterText.ofTotal(info.quantity, s.quantity) : info.quantity}</span
		>
		{#if info.restock}<Badge tone="warning">{t.restockBadge}</Badge>{/if}
	</span>
{/snippet}
{#snippet placeCell(s: StockItem)}
	{@const info = rowInfo(s)}
	<span class="num" title={info.details || undefined}>{dash(info.place)}</span>
{/snippet}
{#snippet priceCell(s: StockItem)}<span class="num">{formatMoney(s.price)}</span>{/snippet}
{#snippet restockCell(s: StockItem)}
	{@const threshold = rowInfo(s).threshold}
	<span class="num">{threshold > 0 ? threshold : '—'}</span>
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
	{:else if view.restock && view.query.trim() === '' && view.category === null && !view.availability}
		<EmptyState title={t.noRestock} description={t.noRestockHint} />
	{:else if view.category !== null && view.point === null && !view.restock && !view.availability && !view.query.trim()}
		<EmptyState
			title={view.category === 0 && tree?.total ? t.noneLeft : t.emptyCategory}
			description={canCreate && view.category ? t.emptyHint : undefined}
		/>
	{:else if filtered}
		<EmptyState title={t.nothingFound} description={t.nothingFoundHint}>
			{#snippet actions()}
				<div class="empty-actions">
					{#if view.category !== null}
						<Button size="sm" onclick={() => selectCategory(null)}>{t.allCategories}</Button>
					{/if}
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
				</div>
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
		<ListFilterField {filter} label={t.filter} {placeholder} />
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
	{#if catalogSupported && tab === 'list'}
		{#if display.phone && (canCreate || canEdit)}
			<DropdownMenu
				label="Ещё действия склада"
				items={[
					{ label: t.catalog.open, icon: BookOpen, onselect: () => (catalog = 'open') },
					{ label: t.load.open, icon: FileInput, onselect: () => (importing = true) }
				]}
			>
				{#snippet trigger(props)}
					<Button {...props} aria-label="Ещё действия склада" iconEnd={ChevronDown}>Ещё</Button>
				{/snippet}
			</DropdownMenu>
		{:else}
			<Button icon={BookOpen} onclick={() => (catalog = 'open')}>{t.catalog.open}</Button>
			{#if canCreate || canEdit}
				<Button icon={FileInput} onclick={() => (importing = true)}>{t.load.open}</Button>
			{/if}
		{/if}
	{/if}
	{#if canCreate && tab === 'list'}
		<Button variant="primary" aria-label={t.add} icon={Plus} onclick={() => add()}
			>{display.phone ? t.addSubmit : t.add}</Button
		>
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
		<div class="views">
			<div class="tab-list">{@render tabs()}</div>
			{#if !view.deleted && (app.points.length || view.point !== null)}
				<div class="point-filter">
					<div class="point-field">
						<Select
							ariaLabel={t.map.points}
							items={pointOptions}
							bind:value={
								() => String(view.point ?? 'all'),
								(id) =>
									selectPoint(
										id === null || id === 'all' ? null : id === NO_POINT ? NO_POINT : Number(id)
									)
							}
						/>
					</div>
					{#if canAssign}
						<Button onclick={() => (assigning = true)}>{pointFilterText.assign}</Button>
					{/if}
				</div>
			{/if}
		</div>
		{#if treeFailed}
			<Callout tone="warning"
				>{t.loadCategoriesFailed}
				{#snippet actions()}<Button size="sm" onclick={() => void loadTree()}
						>{ru.common.retry}</Button
					>{/snippet}
			</Callout>
		{/if}
		<div class="split">
			{#if !view.deleted && tree && (docked || (!wide && categorySheet))}
				<StockCategoryTree
					data={tree}
					selected={view.category}
					compact={!wide}
					{canEdit}
					onselect={selectCategory}
					oncollapse={() => showTree(false)}
					onchange={refreshCategories}
					ondistribute={() => {
						categorySheet = false;
						distributing = true;
					}}
				/>
			{/if}
			<div class="results">
				{#if !view.deleted && !docked}
					<div class="path">
						<Button
							icon={FolderTree}
							iconEnd={ChevronDown}
							disabled={!tree}
							aria-label={categoryText.title}
							title={selectedPath}
							onclick={() => showTree(true)}>{selectedPath}</Button
						>
						{#if view.category !== null}<IconButton
								label={categoryText.all}
								icon={X}
								onclick={() => selectCategory(null)}
							/>{/if}
					</div>
				{/if}
				{#if display.phone}
					<div class="toolbar">{@render filterField()}</div>
					{#if !view.deleted}<div class="toolbar mobile-actions">
							{@render chips()}
							<div class="phone-actions">{@render addButton()}</div>
						</div>{/if}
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
						<Button
							size="sm"
							variant="ghost"
							onclick={() => change((v) => ({ ...v, asText: true }))}>{t.places.textSearch}</Button
						>
					</p>
				{/if}
				{#if legacy.pending}<LegacyStockNotice {canMigrate} />{/if}
				{#if view.availability}
					<div class="recognised">
						{view.availability === 'unplaced' ? t.map.unplaced : t.map.outOfStock}
						<IconButton
							icon={X}
							size="sm"
							label={t.resetFilter}
							onclick={() => change((v) => ({ ...v, availability: null }))}
						/>
					</div>
				{/if}

				{#if view.map}
					{#key mapRevision}
						<StockMap
							query={mapQuery}
							point={view.point}
							cell={openStockCell(page.url.searchParams)}
							canEdit={app.can('stock_edit')}
							onpoint={selectPoint}
							oncell={(code) => navigate({ ...view, query: filter.text }, null, true, code)}
							onopenitem={openFromMap}
							onavailability={(availability) =>
								navigate({ ...view, map: false, availability, query: filter.text }, null, false)}
						/>
					{/key}
				{:else if display.phone}
					<InfiniteList
						items={list.rows}
						key={itemId}
						loading={list.loading}
						onendreached={() => list.loadMore()}
						loadError={list.error?.message}
						onretry={() => list.loadMore()}
						{empty}
					>
						{#snippet item(s)}
							{@const info = rowInfo(s)}
							<div use:rowMenu={() => contextMenu(s)}>
								<ListCard
									number={s.display_name}
									title={info.elsewhere
										? pointFilterText.ofTotal(t.pieces(info.quantity), s.quantity)
										: t.pieces(info.quantity)}
									subtitle={[formatMoney(s.price), searchDevice(s, view.query)]
										.filter(Boolean)
										.join(' · ')}
									meta={info.place || undefined}
									status={info.restock ? { name: t.restockBadge, color: 'orange' } : undefined}
									active={openId === s.id}
									onclick={() => selectItem(s)}
								/>
							</div>
						{/snippet}
					</InfiniteList>
				{:else}
					<div class="table">
						<DataTable
							viewKey={queryKey}
							rows={list.rows}
							columns={COLUMNS}
							rowId={itemId}
							storageKey="stock"
							ariaLabel={t.title}
							sort={view.sort}
							onsortchange={(sort) => change((v) => ({ ...v, sort }))}
							bind:activeId
							onopen={selectItem}
							{contextMenu}
							loading={list.loading}
							onendreached={() => list.loadMore()}
							loadError={list.error?.message}
							onretry={() => list.loadMore()}
							{empty}
						/>
					</div>
				{/if}
			</div>
		</div>
	</div>

	{#if catalogSupported && catalog && tab === 'list'}
		<StockCatalogSheet
			bind:this={catalogSheet}
			onchanged={() => stockPanel?.refreshOffers()}
			visible={catalog === 'open'}
			onclose={() => (catalog = null)}
			onimport={() => (importing = true)}
			onadd={addOffer}
			onopenitem={openCatalogItem}
			onshowdeleted={showDeleted}
		/>
	{/if}
	{#if catalogSupported && importing}
		<StockLoadSheet
			{categories}
			{preferredPoint}
			categoryId={view.category || null}
			onclose={() => (importing = false)}
			onchanged={() => {
				refreshStock();
				stockPanel?.refreshOffers();
			}}
			onrefresh={async () => {
				void loadTree();
				void legacy.refresh();
				try {
					await app.refreshCatalogs();
				} catch (e) {
					toast.show({ message: errorReason(e), tone: 'danger' });
				}
			}}
			onshowdeleted={showDeleted}
			onopenitem={openCatalogItem}
			oncatalog={() => (catalog = 'open')}
			onallpoints={filtered ? showAll : undefined}
		/>
	{/if}
	<StockPanel
		bind:this={stockPanel}
		{categories}
		oncatalog={() => (catalog = 'open')}
		oncopy={add}
		preferredPoint={view.point === NO_POINT ? null : (view.point ?? undefined)}
		oncategorymap={(id) => {
			filter.cancel();
			navigate(
				{ ...defaultStockView(), category: id ?? 0, point: view.point, map: true },
				null,
				false,
				null
			);
		}}
		itemId={tab === 'list' ? openId : null}
		onclose={closeItem}
		onchanged={itemChanged}
		ondeleted={() => {
			list.load(query);
			void loadTree();
		}}
	/>
	{#if canAssign && assigning}
		<StockPointAssignmentDialog
			points={app.points}
			query={filter.text === view.query
				? query
				: stockViewToQuery(withStockQuery(view, filter.text))}
			onclose={() => (assigning = false)}
			onsaved={() => {
				assigning = false;
				list.refresh();
				toast.show({ message: pointFilterText.saved, tone: 'success' });
			}}
		/>
	{/if}
	{#if canEdit && distributing}
		<StockDistributionDialog
			{categories}
			onclose={() => (distributing = false)}
			onsaved={() => {
				distributing = false;
				refreshCategories();
				toast.show({ message: t.distribution.saved, tone: 'success' });
			}}
		/>
	{/if}
	{#if view.deleted}
		{#if deletedInfo}
			<Dialog
				size="sm"
				bind:open={() => deletedInfo !== null, (open) => !open && (deletedInfo = null)}
				title={deletedInfo.display_name}
				description={[
					t.article(deletedInfo.id),
					t.pieces(deletedInfo.quantity),
					formatMoney(deletedInfo.price)
				].join(' · ')}
			>
				<div>Удалена {formatFull(deletedInfo.updated_at)}</div>
				{#if deletedInfo.note}<p class="deleted-note">{deletedInfo.note}</p>{/if}
			</Dialog>
		{/if}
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
		<StockAddDialog
			{categories}
			{preferredPoint}
			categoryId={view.category || null}
			bind:open={
				() => adding,
				(value) => {
					adding = value;
					if (!value) {
						sample = null;
						selectedOffer = null;
					}
				}
			}
			offer={selectedOffer ?? undefined}
			onopenitem={openCatalogItem}
			onshowdeleted={showDeleted}
			seed={sample?.seed}
			sourceId={sample?.id}
			legacyPending={legacy.pending}
			pendingImportId={legacy.pendingId}
			onrefreshlegacy={legacy.refresh}
			oncheck={refreshStock}
			oncreated={created}
		/>
	{/if}
{/if}

<style>
	.deleted-note {
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.views,
	.point-filter {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-width: 0;
		flex-wrap: wrap;
	}
	.tab-list {
		flex: 1 1 17rem;
		min-width: 0;
	}
	.point-filter {
		gap: var(--space-2);
		flex-wrap: nowrap;
		max-width: 100%;
	}
	.point-field {
		width: 14rem;
		min-width: 0;
	}
	.phone .point-filter,
	.phone .tab-list {
		flex-basis: 100%;
	}
	.phone .point-field {
		flex: 1;
	}
	.empty-actions {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
		justify-content: center;
	}
	.split,
	.results {
		display: flex;
		gap: var(--space-3);
		flex: 1;
		min-width: 0;
		min-height: 0;
	}
	.results {
		flex-direction: column;
	}
	.phone .split,
	.phone .results {
		display: contents;
	}
	.path {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		min-width: 0;
	}
	.path :global(.btn) {
		max-width: 100%;
		min-width: 0;
		color: var(--accent-text);
	}
	.path :global(.inner),
	.path :global(.text) {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.path :global(svg) {
		flex: none;
	}
	.phone .path :global(.btn) {
		flex: 1;
	}
	.mobile-actions {
		justify-content: space-between;
		flex-wrap: wrap;
	}
	:global([data-width='sm']) .toolbar {
		flex-wrap: wrap;
	}
	:global([data-width='sm']) .toolbar .filter {
		flex-basis: 100%;
		max-width: none;
	}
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
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
	}
	.phone-actions {
		display: flex;
		max-width: 100%;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.phone-actions :global(.btn) {
		min-height: var(--touch-target);
		max-width: 100%;
		white-space: normal;
		overflow-wrap: anywhere;
	}
	.filter {
		flex: 1 1 13rem;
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
	.match {
		color: var(--accent-text);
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
