<!-- «Карта» склада (plan 8.6): the racks as cards with the grids of their cells, the cell found by the
     filter marked. The point, the open cell and the filter live in the address of «Склад»; the arranging
     mode («Изменить расстановку») is only of this screen. -->
<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import Warehouse from '@lucide/svelte/icons/warehouse';
	import { untrack } from 'svelte';
	import type { StockCell } from '$api/StockCell';
	import type { StockCellRef } from '$api/StockCellRef';
	import type { StockRack } from '$api/StockRack';
	import type { StockRackQuery } from '$api/StockRackQuery';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { deleteStockRack, listStock, listStockRacks, reorderStockRacks } from '#lib/api/stock.js';
	import { batched } from '#lib/app/batched.js';
	import { app } from '#lib/app/context.svelte.js';
	import { cellMenu } from '#lib/context-menu/stock.js';
	import { ru } from '#lib/i18n/ru.js';
	import { openPreview } from '#lib/print/print.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import CellPanel from './CellPanel.svelte';
	import RackCard from './RackCard.svelte';
	import RackDialog from './RackDialog.svelte';
	import { cellParam, moveRack, NO_POINT, pointOptions, racksOfPoint } from './racks.js';

	let {
		query,
		point,
		cell,
		canEdit,
		onpoint,
		oncell,
		onopenitem,
		onavailability
	}: {
		/** The filter of the list: the cells with a matching position are marked. */
		query: StockRackQuery;
		/** The point chosen in the address; none — the point of this computer, or the first. */
		point: number | typeof NO_POINT | null;
		/** The cell open in the panel (from the address). */
		cell: StockCellRef | null;
		canEdit: boolean;
		onpoint: (value: number | typeof NO_POINT) => void;
		oncell: (code: string | null) => void;
		onopenitem: (id: number) => void;
		onavailability?: (value: 'unplaced' | 'empty') => void;
	} = $props();

	const t = ru.stock.map;
	const queryKey = $derived(JSON.stringify(query));
	const category = $derived(query.uncategorized ? 0 : (query.category_id ?? null));
	const scoped = $derived(query.service_point_id !== undefined);
	const showAvailability = $derived(category !== null || scoped);

	let racks = $state.raw<StockRack[]>([]);
	let loadedKey = $state<string | null>(null);
	let successfulKey = $state<string | null>(null);
	const hasData = $derived(successfulKey === queryKey);
	const loaded = $derived(loadedKey === queryKey);
	let availability = $state.raw<{ unplaced: number; empty: number } | null>(null);
	let countFailed = $state(false);
	let failed = $state<string | null>(null);
	let editing = $state(false);
	let moving = $state(false);
	let rackDialog = $state<{ open: boolean; rack?: StockRack }>({ open: false });
	let deleting = $state<StockRack | null>(null);
	let confirming = $state(false);
	let cellPanel = $state<CellPanel>();

	function canPlace(rack: StockRack) {
		return canEdit && !app.points.some((p) => p.id === rack.service_point_id && p.archived);
	}

	function contextMenu(rack: StockRack, cell: StockCell) {
		const source = {
			ref: { rack_id: rack.id, shelf: cell.shelf, cell: cell.cell },
			code: cell.code
		};
		return cellMenu(rack.id, cell, {
			open: () => oncell(cellParam(rack.id, cell.shelf, cell.cell)),
			put: canPlace(rack) ? () => cellPanel?.placeIn(source, rack.service_point_id) : undefined,
			print: () => cellPanel?.printSticker(source)
		});
	}

	let ask = 0;
	let active: AbortController | undefined;
	const refresh = batched(() => void load());
	// Сбой подсчёта позиций вне карты не должен скрыть сами шкафы.
	async function countAvailability(mine: number, signal: AbortSignal) {
		try {
			const [unplaced, empty] = await Promise.all([
				listStock({ ...query, unplaced_only: true, limit: 1 }, signal),
				listStock({ ...query, out_of_stock: true, limit: 1 }, signal)
			]);
			if (mine !== ask || signal.aborted) return;
			availability = { unplaced: unplaced.total, empty: empty.total };
			countFailed = false;
		} catch {
			if (mine === ask && !signal.aborted) countFailed = true;
		}
	}

	/** The racks as the server has them now; a slower older answer never replaces a newer one. */
	async function load() {
		refresh.cancel();
		const mine = ++ask;
		active?.abort();
		active = new AbortController();
		const { signal } = active;
		const key = queryKey;
		if (showAvailability && onavailability) void countAvailability(mine, signal);
		try {
			const next = await listStockRacks(query, signal);
			if (mine !== ask || signal.aborted) return;
			racks = next;
			successfulKey = key;
			if (shown.length === 0) editing = false;
			failed = null;
		} catch (e) {
			if (mine !== ask || signal.aborted) return;
			if (e instanceof ApiError && (e.status === 401 || e.status === 403)) {
				successfulKey = null;
				racks = [];
				editing = false;
				rackDialog = { open: false };
				deleting = null;
				confirming = false;
			}
			failed = errorMessage(e);
		} finally {
			if (mine === ask) loadedKey = key;
		}
	}
	$effect(() => {
		const stopStock = watchListChanges('stock', refresh.call);
		const stopOrders = watchListChanges('order', refresh.call);
		return () => {
			stopStock();
			stopOrders();
			refresh.cancel();
			++ask;
			active?.abort();
		};
	});
	$effect(() => {
		void queryKey;
		availability = null;
		countFailed = false;
		untrack(() => void load());
	});

	// На конкретной точке без шкафов может быть товар. Шкафы других точек
	// остаются доступны для перемещения, но в этой раскладке не показываются.
	const visible = $derived(
		!hasData ? [] : scoped && point !== null ? racksOfPoint(racks, String(point)) : racks
	);
	const options = $derived(hasData ? pointOptions(racks, app.points) : []);
	const acrossPoints = $derived(!scoped && options.length > 1);
	const found = $derived(
		visible.reduce((sum, r) => sum + r.cells.filter((c) => c.found).length, 0)
	);
	const chosen = $derived.by(() => {
		if (scoped && point !== null) return String(point);
		if (target) return String(target.point);
		const firstMatch = visible.find((r) => r.cells.some((c) => c.found));
		const wanted = [
			point,
			firstMatch ? (firstMatch.service_point_id ?? NO_POINT) : null,
			app.point
		].map((p) => (p === null ? null : String(p)));
		return wanted.find((w) => options.some((o) => o.value === w)) ?? options[0]?.value ?? null;
	});
	const shown = $derived(acrossPoints && chosen !== null ? racksOfPoint(visible, chosen) : visible);
	/** The point is offered in `SegmentedControl` as text; the address keeps a number or `none`. */
	const pointValue = $derived(chosen ?? '');
	const preferredPoint = $derived(
		app.points.find(
			(p) => !p.archived && (chosen === null ? p.id === app.point : String(p.id) === chosen)
		)?.id
	);

	const target = $derived.by(() => {
		if (!cell) return null;
		const rack = visible.find((r) => r.id === cell.rack_id);
		const found = rack?.cells.find((c) => c.shelf === cell.shelf && c.cell === cell.cell);
		return found
			? { ref: cell, code: found.code, point: rack?.service_point_id ?? NO_POINT }
			: null;
	});

	async function move(rack: StockRack, dir: -1 | 1) {
		if (moving) return;
		const order = moveRack(racks, rack.id, dir);
		if (!order) return;
		moving = true;
		try {
			await reorderStockRacks(
				order,
				racks.map((r) => r.id)
			);
			// До ответа на повторное чтение может прийти новое событие об этой же записи.
			const index = Object.fromEntries(order.map((id, i) => [id, i]));
			racks = racks.toSorted(
				(a, b) => (index[a.id] ?? order.length) - (index[b.id] ?? order.length)
			);
		} catch (e) {
			toast.show({ message: t.reorderFailed(errorMessage(e)), tone: 'danger' });
		} finally {
			moving = false;
		}
		await load();
	}

	async function remove() {
		const rack = deleting;
		if (!rack) return;
		try {
			await deleteStockRack(rack.id);
			toast.show({ message: t.deleted(rack.code), tone: 'success' });
		} catch (e) {
			toast.show({ message: t.deleteFailed(errorMessage(e)), tone: 'danger' });
		}
		await load();
	}

	const stickers = (rack: StockRack) =>
		openPreview('cell_sticker', { rackId: rack.id, code: rack.code });
	const addRack = () => (rackDialog = { open: true });
</script>

<div class="map">
	{#if hasData && failed !== null}
		<Callout tone="warning" title={t.loadFailed}
			>{failed}
			{#snippet actions()}
				<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button>
			{/snippet}
		</Callout>
	{/if}
	{#if showAvailability && hasData}
		<div class="bar">
			{#if category !== null}
				<span class="matches">{acrossPoints ? t.foundCellsAll : t.foundCells} · {found}</span>
			{/if}
			{#if countFailed}
				<Callout tone="warning">
					{t.countFailed}
					{#snippet actions()}
						<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button>
					{/snippet}
				</Callout>
			{:else if availability && onavailability}
				{#if availability.unplaced > 0}
					<Button size="sm" onclick={() => onavailability?.('unplaced')}>
						{t.unplaced} · {availability.unplaced}
					</Button>
				{/if}
				{#if availability.empty > 0}
					<Button size="sm" onclick={() => onavailability?.('empty')}>
						{t.outOfStock} · {availability.empty}
					</Button>
				{/if}
			{/if}
		</div>
	{/if}
	{#if canEdit && shown.length > 0}
		<div class="bar">
			<Switch label={t.editMode} bind:checked={editing} />
			{#if editing}
				<Button size="sm" icon={Plus} onclick={addRack}>{t.addRack}</Button>
			{/if}
		</div>
	{/if}
	{#if options.length > 1}
		<SegmentedControl
			label={t.points}
			{options}
			hint={found ? t.foundHint : undefined}
			bind:value={() => pointValue, (v) => onpoint(v === NO_POINT ? NO_POINT : Number(v))}
		/>
	{/if}
	{#if hasData && cell && !target}
		<Callout tone="warning">
			{t.missingCell}
			{#snippet actions()}
				<Button size="sm" onclick={() => oncell(null)}>{ru.common.close}</Button>
			{/snippet}
		</Callout>
	{/if}

	{#if !loaded}
		<Skeleton />
	{:else if !hasData && failed !== null}
		<EmptyState title={t.loadFailed} description={failed}>
			{#snippet actions()}
				<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button>
			{/snippet}
		</EmptyState>
	{:else if shown.length === 0}
		<EmptyState
			icon={Warehouse}
			title={scoped ? t.nothingOnPoint : t.empty}
			description={canEdit ? t.emptyHint : undefined}
		>
			{#snippet actions()}
				{#if canEdit}
					<Button variant="primary" icon={Plus} onclick={addRack}>{t.addRack}</Button>
				{/if}
			{/snippet}
		</EmptyState>
	{:else}
		<div class="racks">
			{#each shown as rack (rack.id)}
				<RackCard
					{rack}
					contextMenu={(cell) => contextMenu(rack, cell)}
					selected={target !== null && target.ref.rack_id === rack.id ? target.code : null}
					{editing}
					canMoveUp={!moving && moveRack(racks, rack.id, -1) !== null}
					canMoveDown={!moving && moveRack(racks, rack.id, 1) !== null}
					onselect={(code) => {
						const c = rack.cells.find((x) => x.code === code);
						if (c) oncell(cellParam(rack.id, c.shelf, c.cell));
					}}
					onedit={() => (rackDialog = { open: true, rack })}
					ondelete={() => {
						deleting = rack;
						confirming = true;
					}}
					onmove={(dir) => void move(rack, dir)}
					onstickers={() => stickers(rack)}
				/>
			{/each}
		</div>
	{/if}
</div>

<CellPanel
	bind:this={cellPanel}
	{target}
	servicePointId={query.service_point_id}
	restock={query.restock}
	{category}
	racks={shown}
	{canPlace}
	onclose={() => oncell(null)}
	onchanged={() => void load()}
	{onopenitem}
/>

{#if canEdit}
	<RackDialog
		bind:open={rackDialog.open}
		{preferredPoint}
		rack={rackDialog.rack}
		points={app.points}
		onsaved={() => void load()}
	/>
	<ConfirmDialog
		bind:open={confirming}
		title={t.deleteTitle(deleting?.code ?? '')}
		description={t.deleteText}
		confirmLabel={t.deleteRack}
		onconfirm={remove}
	/>
{/if}

<style>
	.map {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		flex: 1;
		min-height: 0;
		overflow: auto;
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.matches {
		color: var(--text-2);
		font-weight: 500;
	}
	.racks {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		gap: var(--space-3);
	}
	.racks > :global(*) {
		box-sizing: border-box;
		min-width: 0;
		max-width: 100%;
	}
</style>
