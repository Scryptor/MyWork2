<!-- Точная правка и операции по точкам используют одну очередь изменений позиции. -->
<script lang="ts">
	import ArrowRightLeft from '@lucide/svelte/icons/arrow-right-left';
	import MapPinPlus from '@lucide/svelte/icons/map-pin-plus';
	import Minus from '@lucide/svelte/icons/minus';
	import Plus from '@lucide/svelte/icons/plus';
	import Settings2 from '@lucide/svelte/icons/settings-2';
	import Warehouse from '@lucide/svelte/icons/warehouse';
	import type { StockOpenReturn } from '$api/StockOpenReturn';
	import type { StockPlace } from '$api/StockPlace';
	import type { StockRack } from '$api/StockRack';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { getStockItem, moveStock, putStock, stockReturns, unplaceStock } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { formatFull } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { groupDigits } from '#lib/format/digits.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Section from '#lib/ui/Section.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { balanceText as b } from './balance-text.js';
	import { stockUnsavedText, type StockEditor } from './editor.svelte.js';
	import { MAX_STOCK_QUANTITY } from './fields.js';
	import PlaceDialog from './PlaceDialog.svelte';
	import { balanceRows, canTransferStock, cellOf, pointName } from './places.js';
	import StockBalanceDialog from './StockBalanceDialog.svelte';
	import StockOperationDialog, { type StockAction } from './StockOperationDialog.svelte';

	let {
		editor,
		racks,
		onretryracks,
		ongone,
		canEdit,
		preferredPoint
	}: {
		editor: StockEditor;
		racks: StockRack[] | null;
		onretryracks?: () => void;
		ongone: (ed: StockEditor) => void;
		canEdit: boolean;
		/** null — фильтр «Без точки», undefined — все точки. */
		preferredPoint?: number | null;
	} = $props();

	const t = ru.stock.places;
	const item = $derived(editor.item);
	const points = $derived(app.activePoints);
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
		function includeEmpty(id: number | null) {
			if (rows.some((r) => r.service_point_id === id)) return;
			rows.push({ service_point_id: id, quantity: 0, unplaced: 0, restock_threshold: null });
		}
		if (canAdjust) {
			if (keepUnassigned) includeEmpty(null);
			if (preferredPoint !== undefined && active(preferredPoint)) includeEmpty(preferredPoint);
			if (!rows.some((row) => active(row.service_point_id))) {
				const fallback = first ?? (points.length === 1 ? points[0]!.id : null);
				includeEmpty(active(fallback) ? fallback : null);
			}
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
	let operation = $state.raw<StockAction | null>(null);
	let pending = $state.raw<StockOpenReturn[]>([]);
	let loadError = $state('');
	let retry = $state(0);

	// Уведомления приходят и при закрытии возврата без изменения количества.
	// Редактор пропустит устаревшую версию и не затрёт несохранённую правку.
	$effect(() => {
		if (!app.stockOperationsSupported) return;
		const ed = editor;
		let request: AbortController | undefined;
		const stop = watchListChanges('stock', async () => {
			request?.abort();
			const controller = new AbortController();
			request = controller;
			try {
				const fresh = await getStockItem(ed.item.id, controller.signal);
				if (!controller.signal.aborted) ed.receive(fresh);
			} catch (error) {
				if (controller.signal.aborted) return;
				if (error instanceof ApiError && error.code === 'not_found') ongone(ed);
				else toast.show({ message: errorReason(error), tone: 'danger' });
			}
		});
		return () => {
			stop();
			request?.abort();
		};
	});

	$effect(() => {
		void retry;
		loadError = '';
		pending = [];
		if (!app.stockOperationsSupported) return;
		const id = item.id;
		void item.version;
		const controller = new AbortController();
		stockReturns(id, controller.signal).then(
			(rows) => {
				if (!controller.signal.aborted) pending = rows;
			},
			(e) => {
				if (!controller.signal.aborted) loadError = errorReason(e);
			}
		);
		return () => controller.abort();
	});

	async function ready() {
		if (await editor.flush()) return true;
		toast.show({ message: stockUnsavedText(editor), tone: 'danger' });
		return false;
	}

	async function edit(mode: 'adjust' | 'transfer' | 'assign', initialPoint?: number) {
		if (!canAdjust || preparing) return;
		preparing = true;
		try {
			if (!(await ready()) || !canAdjust) return;
			if (mode === 'transfer') {
				// После загрузки и автосохранения остаток мог измениться. Только «Все точки»
				// допускает выбор первого доступного источника. Ноль означает «Без точки».
				const source = balances.find(
					(r) =>
						r.quantity > 0 &&
						(initialPoint === undefined || (r.service_point_id ?? 0) === initialPoint)
				);
				if (!source || !canTransferStock(item, points.length > 0)) {
					toast.show({
						message: 'Остаток изменился. Проверьте точку отправления и повторите перемещение.',
						tone: 'danger'
					});
					return;
				}
				initialPoint = source.service_point_id ?? 0;
			}
			dialog = { mode, initialPoint };
		} finally {
			preparing = false;
		}
	}

	export function editBalance(transfer: boolean, sourcePoint?: number) {
		if (transfer) return edit('transfer', sourcePoint);
		const initial = balances.find((r) => active(r.service_point_id));
		return edit('adjust', initial?.service_point_id ?? 0);
	}

	async function start(action: StockAction) {
		if (!canAdjust || preparing) return;
		preparing = true;
		try {
			if (await ready()) operation = action;
		} finally {
			preparing = false;
		}
	}

	async function openPlacement(source: StockPlace | number) {
		if (!canEdit || preparing) return;
		preparing = true;
		try {
			if (!(await ready())) return;
			if (typeof source === 'number') putting = source;
			else moving = source;
		} finally {
			preparing = false;
		}
	}

	async function unplace(p: StockPlace) {
		try {
			await editor.run(() => unplaceStock(item.id, cellOf(p)));
		} catch (e) {
			toast.show({ message: t.failed(errorReason(e)), tone: 'danger' });
		}
	}
</script>

<Section title={b.title} icon={Warehouse} region>
	{#snippet actions()}
		<strong class="num" aria-live="polite">{b.total(ru.stock.pieces(item.quantity))}</strong>
	{/snippet}
	{#if canEdit && onretryracks}
		<Callout tone="warning"
			>{t.racksFailed}
			{#snippet actions()}
				<Button size="sm" onclick={onretryracks}>{ru.common.retry}</Button>
			{/snippet}
		</Callout>
	{/if}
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
							onclick={() => void start({ point, step: -1 })}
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
							onclick={() => void start({ point, step: 1 })}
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
										onclick={() => void openPlacement(p)}>{t.move}</Button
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
								onclick={() => void openPlacement(row.service_point_id ?? 0)}>{t.put}</Button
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

	{#if canAdjust && (points.length || balances.some((row) => row.service_point_id))}
		<div class="balance-actions">
			<Button
				size="sm"
				icon={Settings2}
				disabled={preparing}
				onclick={() => void editBalance(false)}>{b.edit}</Button
			>
			{#if canTransferStock(item, points.length > 0)}
				<Button
					size="sm"
					icon={ArrowRightLeft}
					disabled={preparing}
					onclick={() => void editBalance(true)}>{b.move}</Button
				>
			{/if}
		</div>
	{/if}
	{#if racks !== null && !hasRacks}<p class="hint">{t.noRacks}</p>{/if}
	{#if loadError}
		<Callout tone="danger"
			>Не удалось загрузить возвраты. {loadError}
			{#snippet actions()}<Button size="sm" onclick={() => retry++}>{ru.common.retry}</Button
				>{/snippet}
		</Callout>
	{/if}
	{#if pending.length}
		<div class="pending">
			<strong>Ждём решения поставщика</strong>
			{#each pending as entry (entry.id)}
				<div class="return">
					<span
						>{entry.point} · {ru.stock.pieces(entry.quantity)} · {formatMoney(
							entry.quantity * entry.unit_price
						)}</span
					>
					<span class="hint"
						>№{entry.id} · {formatFull(entry.created_at)}{entry.note
							? ' · ' + entry.note
							: ''}</span
					>
					{#if canAdjust && active(entry.point_id || null)}
						<Button
							size="sm"
							disabled={preparing}
							aria-label={'Закрыть возврат №' + entry.id}
							onclick={() => void start({ pending: entry })}>Закрыть возврат</Button
						>
					{:else if canAdjust}<span class="hint">Для решения восстановите точку из архива.</span
						>{/if}
				</div>
			{/each}
		</div>
	{/if}
</Section>

{#if canAdjust && operation}
	<StockOperationDialog
		bind:open={() => operation !== null, (v) => !v && (operation = null)}
		{editor}
		action={operation}
		ondone={(id) => {
			if (!id) keepUnassigned = true;
		}}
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
		onsubmit={async (position, ref, quantity, service_point_id) => {
			await editor.run(
				(version) => putStock(position.id, { version, place: ref, quantity, service_point_id }),
				{ expectedVersion: position.version }
			);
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
		onsubmit={async (position, to, quantity) => {
			const from = moving;
			if (!from) return;
			await editor.run(
				(version) => moveStock(position.id, { version, from: cellOf(from), to, quantity }),
				{ expectedVersion: position.version }
			);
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
		width: max(var(--row-height), var(--control-md));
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
	:global([data-width='xs']) .counter .step {
		width: var(--control-lg);
	}
	:global([data-width='xs']) .counter button {
		min-height: var(--control-lg);
	}
	.pending,
	.return {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.pending {
		border-radius: var(--radius-md);
		padding: var(--space-3);
		background: var(--surface-2);
	}
	.return + .return {
		padding-top: var(--space-2);
		border-top: 1px solid var(--border);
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
