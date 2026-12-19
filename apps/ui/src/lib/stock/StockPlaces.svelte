<!-- Точная правка и быстрые шаги используют одну очередь изменений позиции. -->
<script lang="ts">
	import ArrowRightLeft from '@lucide/svelte/icons/arrow-right-left';
	import MapPinPlus from '@lucide/svelte/icons/map-pin-plus';
	import Minus from '@lucide/svelte/icons/minus';
	import Plus from '@lucide/svelte/icons/plus';
	import Settings2 from '@lucide/svelte/icons/settings-2';
	import Warehouse from '@lucide/svelte/icons/warehouse';
	import type { StockBalance } from '$api/StockBalance';
	import type { StockPlace } from '$api/StockPlace';
	import type { StockRack } from '$api/StockRack';
	import { errorMessage, errorReason } from '#lib/api/client.js';
	import {
		getStockItem,
		moveStock,
		putStock,
		saveStockBalance,
		unplaceStock
	} from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { groupDigits } from '#lib/format/digits.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Section from '#lib/ui/Section.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { balanceText as b } from './balance-text.js';
	import { stockUnsavedText, type StockEditor } from './editor.svelte.js';
	import { MAX_STOCK_QUANTITY } from './fields.js';
	import PlaceDialog from './PlaceDialog.svelte';
	import { balanceRows, cellOf, pointName } from './places.js';
	import StockBalanceDialog from './StockBalanceDialog.svelte';

	let {
		editor,
		racks,
		canEdit,
		preferredPoint
	}: {
		editor: StockEditor;
		racks: StockRack[] | null;
		canEdit: boolean;
		/** null — фильтр «Без точки», undefined — все точки. */
		preferredPoint?: number | null;
	} = $props();

	const t = ru.stock.places;
	const item = $derived(editor.item);
	const points = $derived(app.points.filter((p) => !p.archived));
	const hasRacks = $derived((racks?.length ?? 0) > 0);
	const canAdjust = $derived(canEdit && !!item.balances);
	const active = (id: number | null) => id === null || points.some((p) => p.id === id);
	const label = (id: number | null) =>
		id === null ? ru.stock.map.noPoint : pointName(app.points, id);
	// Нулевой остаток без точки не возвращается сервером. Не убираем его из-под курсора после «−».
	let keepUnassigned = $state(false);
	const balances = $derived.by(() => {
		const rows = [...balanceRows(item)];
		const first = preferredPoint === undefined ? app.point : preferredPoint;
		if (
			canAdjust &&
			!rows.some((r) => r.service_point_id === null) &&
			(keepUnassigned || preferredPoint === null)
		) {
			rows.push({ service_point_id: null, quantity: 0, unplaced: 0, restock_threshold: null });
		}
		if (!rows.length && canAdjust) {
			const fallback = first ?? (points.length === 1 ? points[0]!.id : null);
			rows.push({
				service_point_id: active(fallback) ? fallback : null,
				quantity: 0,
				unplaced: 0,
				restock_threshold: null
			});
		}
		const rank = (id: number | null) =>
			id === first && (first !== null || preferredPoint === null) ? 0 : id === null ? 2 : 1;
		return rows.sort((a, b) => rank(a.service_point_id) - rank(b.service_point_id));
	});
	let putting = $state<number | null>(null);
	let moving = $state<StockPlace | null>(null);
	let dialog = $state<{ mode: 'adjust' | 'transfer' | 'assign'; initialPoint?: number } | null>(
		null
	);
	let preparing = $state(false);
	let problem = $state('');
	let confirmation = $state.raw<{ row: StockBalance; cell: string; version: number } | null>(null);

	async function ready() {
		problem = '';
		if (await editor.flush()) return true;
		toast.show({ message: stockUnsavedText(editor), tone: 'danger' });
		return false;
	}

	async function edit(mode: 'adjust' | 'transfer' | 'assign', initialPoint?: number) {
		if (!canAdjust || preparing) return;
		preparing = true;
		try {
			if (await ready()) dialog = { mode, initialPoint };
		} finally {
			preparing = false;
		}
	}

	async function step(row: StockBalance, delta: -1 | 1, confirmed?: number) {
		if (!canAdjust || preparing || !active(row.service_point_id)) return;
		if (delta < 0 ? !row.quantity : item.quantity >= MAX_STOCK_QUANTITY) return;
		preparing = true;
		try {
			if (!(await ready())) return;
			const current = balances.find((r) => r.service_point_id === row.service_point_id);
			// Пока сохранялось примечание, коллега мог успеть переместить деталь.
			if (
				!current ||
				current.quantity !== row.quantity ||
				current.unplaced !== row.unplaced ||
				(confirmed !== undefined && confirmed !== item.version)
			) {
				problem = b.changed;
				return;
			}
			const { id, version } = item;
			if (delta < 0 && !row.unplaced && confirmed === undefined) {
				const cell = item.places.find((p) => (p.service_point_id ?? null) === row.service_point_id);
				if (!cell) {
					problem = b.changed;
					return;
				}
				confirmation = { row, cell: cell.code, version };
				return;
			}
			const body = {
				version,
				service_point_id: row.service_point_id ?? 0,
				quantity: row.quantity + delta,
				restock_threshold: current.restock_threshold
			};
			await editor.run(() => saveStockBalance(id, body), { expectedVersion: version });
			keepUnassigned = row.service_point_id === null && !body.quantity;
		} catch (e) {
			problem = isConflict(e) ? b.changed : errorReason(e);
		} finally {
			preparing = false;
		}
	}

	async function unplace(p: StockPlace) {
		try {
			await editor.run(() => unplaceStock(item.id, cellOf(p)));
		} catch (e) {
			toast.show({ message: t.failed(errorMessage(e)), tone: 'danger' });
		}
	}
</script>

<Section title={b.title} icon={Warehouse} region>
	{#snippet actions()}
		<strong class="num" aria-live="polite">{b.total(ru.stock.pieces(item.quantity))}</strong>
	{/snippet}
	{#each balances as row (row.service_point_id)}
		{@const name = label(row.service_point_id)}
		{@const point = row.service_point_id ?? 0}
		<div class="balance" role="group" aria-label={name}>
			<div class="heading">
				<strong>{name}</strong>
				{#if canAdjust && active(row.service_point_id)}
					<div class="counter" aria-busy={preparing}>
						<button
							type="button"
							class="step"
							aria-label={b.less(name)}
							disabled={preparing || !row.quantity}
							onclick={() => void step(row, -1)}
						>
							<Minus size={16} aria-hidden="true" />
						</button>
						<button
							type="button"
							class="count num"
							disabled={preparing}
							aria-label={b.adjust(name) + ' · ' + ru.stock.pieces(row.quantity)}
							title={b.adjust(name)}
							onclick={() => void edit('adjust', point)}
						>
							{groupDigits(String(row.quantity))}
						</button>
						<button
							type="button"
							class="step"
							aria-label={b.more(name)}
							disabled={preparing || item.quantity >= MAX_STOCK_QUANTITY}
							onclick={() => void step(row, 1)}
						>
							<Plus size={16} aria-hidden="true" />
						</button>
					</div>
				{:else}
					<strong class="num">{ru.stock.pieces(row.quantity)}</strong>
				{/if}
			</div>
			{#if row.restock_threshold !== null}
				<p class="hint">{b.override(row.restock_threshold)}</p>
			{/if}
			<ul>
				{#each item.places.filter((p) => (p.service_point_id ?? null) === row.service_point_id) as p (p.code)}
					<li>
						<span class="num">{t.line(p.code, p.quantity)}</span>
						{#if canEdit}
							<span class="row-actions">
								{#if hasRacks}
									<Button
										size="sm"
										variant="ghost"
										disabled={preparing}
										aria-label={t.label(t.move, p.code)}
										onclick={() => (moving = p)}>{t.move}</Button
									>
								{/if}
								<Button
									size="sm"
									variant="ghost"
									disabled={preparing}
									aria-label={t.label(t.unplace, p.code)}
									onclick={() => void unplace(p)}>{t.unplace}</Button
								>
							</span>
						{/if}
					</li>
				{/each}
				{#if row.unplaced > 0}
					<li>
						<span class="num">{t.unplaced(row.unplaced)}</span>
						{#if canEdit && hasRacks}
							<Button
								size="sm"
								variant="ghost"
								disabled={preparing}
								onclick={() => (putting = row.service_point_id ?? 0)}>{t.put}</Button
							>
						{/if}
					</li>
				{/if}
			</ul>
			{#if canAdjust && !point && row.unplaced && points.length}
				<div class="assign">
					<Button
						variant="ghost"
						size="sm"
						icon={MapPinPlus}
						disabled={preparing}
						onclick={() => void edit('assign', 0)}>{b.assign}</Button
					>
				</div>
			{/if}
		</div>
	{/each}
	{#if problem}<p class="error" role="alert">{problem}</p>{/if}
	{#if canAdjust && (points.length || balances.some((row) => row.service_point_id))}
		<div class="balance-actions">
			<Button
				size="sm"
				icon={Settings2}
				disabled={preparing}
				onclick={() =>
					void edit(
						'adjust',
						balances.find((r) => active(r.service_point_id))?.service_point_id ?? 0
					)}>{b.edit}</Button
			>
			{#if item.quantity > 0 && balances.some((row) => (row.service_point_id !== null && row.quantity > 0) || row.quantity > row.unplaced)}
				<Button
					size="sm"
					icon={ArrowRightLeft}
					disabled={preparing}
					onclick={() =>
						void edit('transfer', balances.find((r) => r.quantity)?.service_point_id ?? 0)}
					>{b.move}</Button
				>
			{/if}
		</div>
	{/if}
	{#if racks !== null && !hasRacks}<p class="hint">{t.noRacks}</p>{/if}
</Section>

{#if canAdjust && confirmation}
	{@const ask = confirmation}
	<ConfirmDialog
		bind:open={() => confirmation !== null, (v) => !v && (confirmation = null)}
		title={b.confirmTitle}
		description={b.confirmCell(label(ask.row.service_point_id), ask.cell, ask.row.quantity - 1)}
		confirmLabel={b.confirmLess}
		tone="primary"
		onconfirm={() => step(ask.row, -1, ask.version)}
	/>
{/if}

{#if canAdjust && dialog}
	<StockBalanceDialog
		bind:open={() => dialog !== null, (v) => !v && (dialog = null)}
		{editor}
		transfer={dialog.mode !== 'adjust'}
		assign={dialog.mode === 'assign'}
		initialPoint={dialog.initialPoint}
	/>
{/if}

{#if canEdit && hasRacks && racks}
	<PlaceDialog
		bind:open={() => putting !== null, (v) => !v && (putting = null)}
		mode="put"
		{racks}
		{item}
		sourcePoint={putting ?? undefined}
		onsubmit={async (_id, ref, quantity, service_point_id) => {
			await editor.run(() => putStock(item.id, { place: ref, quantity, service_point_id }));
		}}
		reload={async (id) => {
			const fresh = await getStockItem(id);
			editor.receive(fresh);
			return fresh;
		}}
	/>
	<PlaceDialog
		bind:open={() => moving !== null, (v) => !v && (moving = null)}
		mode="move"
		{racks}
		{item}
		from={moving ?? undefined}
		onsubmit={async (_id, to, quantity) => {
			const from = moving;
			if (!from) return;
			await editor.run(() => moveStock(item.id, { from: cellOf(from), to, quantity }));
		}}
		reload={async (id) => {
			const fresh = await getStockItem(id);
			editor.receive(fresh);
			return fresh;
		}}
	/>
{/if}

<style>
	.counter {
		display: inline-flex;
		align-items: center;
		padding: var(--space-0-5);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.counter button {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		border: none;
		border-radius: var(--radius-sm);
		background: transparent;
		font: inherit;
		color: var(--text);
		min-height: var(--control-md);
		padding: 0;
		cursor: pointer;
	}
	.counter .step {
		width: var(--row-height);
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.counter .count {
		font-size: var(--text-lg);
		font-weight: 600;
		font-variant-numeric: tabular-nums;
		padding-inline: var(--space-2);
		min-width: var(--space-12);
	}
	.counter button:disabled {
		background: transparent;
		color: var(--text-disabled);
		cursor: not-allowed;
	}
	.counter .step:hover:enabled {
		background: var(--accent);
		color: var(--on-accent);
	}
	.count:hover:enabled {
		background: var(--surface-3);
	}
	:global([data-width='xs']) .counter button {
		min-width: var(--touch-target);
		min-height: var(--touch-target);
	}
	.error {
		margin: 0;
		color: var(--danger-text);
		overflow-wrap: anywhere;
	}
	.balance :global(.btn.ghost) {
		color: var(--accent-text);
	}
	.balance-actions {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	ul:empty {
		display: none;
	}

	.balance {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.balance + .balance {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	.heading,
	.balance-actions,
	.row-actions {
		flex-wrap: wrap;
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.heading strong:first-child {
		flex: 1 1 6rem;
		overflow-wrap: anywhere;
	}

	ul {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		color: var(--text-2);
		font-size: var(--text-sm);
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}

	.hint {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
