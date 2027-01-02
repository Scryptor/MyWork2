<!-- The panel of a cell of the map (plan 8.6): what lies in it, «Положить сюда…» and the sticker of the cell.
     Which cell is open lives in the address of «Склад» (`cell=`); the panel only reads and tells. -->
<script lang="ts">
	import { resolve } from '$app/paths';
	import Printer from '@lucide/svelte/icons/printer';
	import { onDestroy, untrack } from 'svelte';
	import type { StockCellRef } from '$api/StockCellRef';
	import type { StockItem } from '$api/StockItem';
	import type { StockRack } from '$api/StockRack';
	import { getStockItem, putStock } from '#lib/api/stock.js';
	import { ru } from '#lib/i18n/ru.js';
	import { openPreview } from '#lib/print/print.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import SlideOver from '#lib/ui/SlideOver.svelte';
	import { createStockList, type StockList } from '../list.svelte.js';
	import PlaceDialog from '../PlaceDialog.svelte';
	import { sameCell } from '../places.js';

	type CellTarget = { ref: StockCellRef; code: string };
	let {
		target,
		servicePointId,
		restock = false,
		category = null,
		racks,
		canPlace,
		onclose,
		onchanged,
		onopenitem
	}: {
		/** The cell open (from the address); none — the panel is closed. */
		target: CellTarget | null;
		servicePointId?: number;
		restock?: boolean;
		/** null — весь склад, 0 — позиции без категории. */
		category?: number | null;
		racks: StockRack[];
		canPlace: (rack: StockRack) => boolean;
		onclose: () => void;
		/** Something was laid into the cell: the map counts again. */
		onchanged: () => void;
		/** A position of the cell was chosen: it opens in «Список». */
		onopenitem: (id: number) => void;
	} = $props();

	const t = ru.stock.map;

	let list = $state.raw<StockList | null>(null);
	let putting = $state.raw<(CellTarget & { point: number | null }) | null>(null);
	let showAll = $state(false);
	const code = $derived(target?.code);
	const buyouts = $derived(
		racks.find((r) => r.id === target?.ref.rack_id)?.cells.find((c) => c.code === code)?.buyouts ??
			[]
	);
	const filtered = $derived(category !== null && !showAll);
	const restockOnly = $derived(restock && !showAll);

	// Просмотр всей ячейки действует только до смены ячейки или её фильтра.
	$effect(() => {
		void code;
		void category;
		void servicePointId;
		void restock;
		showAll = false;
	});

	/** The units of the position lying in this cell. */
	const quantityHere = (i: StockItem) =>
		i.places.find((p) => p.code === target?.code)?.quantity ?? 0;

	const query = $derived(
		code
			? {
					place: code,
					service_point_id: servicePointId,
					restock: restockOnly || undefined,
					category_id: filtered && category ? category : undefined,
					uncategorized: filtered && category === 0 ? true : undefined,
					sort: 'name' as const
				}
			: null
	);
	let loadedKey = '';
	$effect(() => {
		// В ответе карты могли измениться позиции, даже если код ячейки прежний.
		void target;
		const next = query;
		const key = JSON.stringify(next);
		untrack(() => {
			if (loadedKey === key) {
				list?.refresh();
				return;
			}
			list?.dispose();
			loadedKey = key;
			list = next ? createStockList() : null;
			if (next) list?.load(next);
		});
	});
	onDestroy(() => list?.dispose());

	function retry() {
		if (query) list?.load(query);
	}

	async function put(
		item: StockItem,
		ref: StockCellRef,
		quantity: number,
		service_point_id?: number
	) {
		if (!putting || !placementValid || !sameCell(ref, putting.ref)) return;
		await putStock(item.id, { version: item.version, place: ref, quantity, service_point_id });
		list?.refresh();
		onchanged();
	}

	export function printSticker(source: CellTarget | null) {
		if (!source) return;
		const { rack_id, shelf, cell } = source.ref;
		openPreview('cell_sticker', { rackId: rack_id, shelf, cell, code: source.code });
	}

	function placementRack(source: CellTarget | null) {
		if (!source) return;
		const rack = racks.find((r) => r.id === source.ref.rack_id);
		if (!rack || !canPlace(rack)) return;
		if (
			rack.cells.some(
				(c) => c.code === source.code && c.shelf === source.ref.shelf && c.cell === source.ref.cell
			)
		)
			return rack;
	}

	export function placeIn(source: CellTarget | null, point?: number | null) {
		const rack = placementRack(source);
		if (!source || !rack || (point !== undefined && point !== rack.service_point_id)) return;
		putting = { ...source, point: rack.service_point_id };
	}

	// У перенесённого шкафа могут остаться прежние код и координаты ячейки.
	const placementValid = $derived(
		!!putting && placementRack(putting)?.service_point_id === putting.point
	);
	$effect(() => {
		if (putting && !placementValid) putting = null;
	});
</script>

<SlideOver
	bind:open={() => target !== null, (v) => !v && onclose()}
	title={t.cell(target?.code ?? '')}
>
	<div class="body">
		<div class="actions">
			{#if placementRack(target)}
				<Button variant="primary" onclick={() => placeIn(target)}>{t.putHere}</Button>
			{/if}
			<Button icon={Printer} onclick={() => printSticker(target)}>{t.printSticker}</Button>
		</div>
		{#each buyouts as orderId (orderId)}
			<Button href={resolve(`orders/${orderId}`)}
				>{ru.settlement.buyout} · {ru.reports.orderNumber(orderId)}</Button
			>
		{/each}
		<Section title={restockOnly ? ru.stock.restock : filtered ? t.cellFiltered : t.cellItems}>
			{#snippet actions()}
				{#if category !== null}
					<Button size="sm" onclick={() => (showAll = !showAll)}>
						{showAll ? t.cellShowFiltered : t.cellShowAll}
					</Button>
				{/if}
			{/snippet}
			{#if !list || (list.loading && !list.rows.length)}
				<Skeleton />
			{:else if list.error && (!list.rows.length || list.error.status === 401 || list.error.status === 403)}
				<Callout tone="danger"
					>{t.cellLoadFailed}
					{#snippet actions()}
						<Button size="sm" onclick={retry}>{ru.common.retry}</Button>
					{/snippet}
				</Callout>
			{:else if !list.rows.length}
				{#if !buyouts.length || filtered || restockOnly}
					<p class="hint">
						{filtered ? t.cellNoMatch : restockOnly ? t.cellNoRestock : t.cellEmpty}
					</p>
				{/if}
			{:else}
				<ul>
					{#each list.rows as i (i.id)}
						<li>
							<button type="button" class="item" onclick={() => onopenitem(i.id)}>
								<span class="name">{i.display_name}</span>
								<span class="num">{ru.stock.pieces(quantityHere(i))}</span>
							</button>
						</li>
					{/each}
				</ul>
				{#if list.error}
					<Callout tone="warning"
						>{t.cellLoadFailed}
						{#snippet actions()}
							<Button size="sm" onclick={() => list?.loadMore()}>{ru.common.retry}</Button>
						{/snippet}
					</Callout>
				{:else if list.rows.length < list.total}
					<Button size="sm" busy={list.loading} onclick={() => list?.loadMore()}
						>Показать ещё</Button
					>
				{/if}
			{/if}
		</Section>
	</div>
</SlideOver>

{#if putting && placementValid}
	<PlaceDialog
		bind:open={() => putting !== null, (open) => !open && (putting = null)}
		mode="here"
		{racks}
		cell={putting}
		onsubmit={put}
		reload={getStockItem}
	/>
{/if}

<style>
	.body {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		padding: var(--space-4);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	ul {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.item {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-3);
		width: 100%;
		padding: var(--space-2);
		border: 0;
		border-radius: var(--radius-md);
		background: transparent;
		color: var(--text);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.item:hover {
		background: var(--surface-2);
	}
	.name {
		font-weight: 500;
	}
	.hint {
		margin: 0;
		color: var(--text-3);
	}
</style>
