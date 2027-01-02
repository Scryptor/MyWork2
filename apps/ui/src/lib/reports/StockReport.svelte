<script lang="ts">
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { reportMenu } from '#lib/context-menu/reports.js';
	import { goto } from '$app/navigation';
	import { untrack } from 'svelte';
	import { resolve } from '$app/paths';
	import PackageOpen from '@lucide/svelte/icons/package-open';
	import Undo2 from '@lucide/svelte/icons/undo-2';
	import Clock3 from '@lucide/svelte/icons/clock-3';
	import type { StockReport } from '$api/StockReport';
	import type { StockReportFilter } from '$api/StockReportFilter';
	import type { StockReportRow } from '$api/StockReportRow';
	import type { StockOperationKind } from '$api/StockOperationKind';
	import { errorReason } from '#lib/api/client.js';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { stockReport } from '#lib/api/reports.js';
	import { app } from '#lib/app/context.svelte.js';
	import { createPagedList } from '#lib/app/paged-list.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatFull } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { stockItemHref } from '#lib/stock/view.js';
	import StockWriteDialog from '#lib/stock/StockWriteDialog.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	let { query }: { query: StockReportFilter } = $props();
	const kinds: Record<StockOperationKind, string> = {
		damage: 'Брак',
		loss: 'Утеря',
		purchase: 'Закупка',
		supplier_refund: 'Возврат с возмещением',
		supplier_return: 'Передано поставщику',
		refund: 'Возмещение от поставщика',
		replacement: 'Получена замена',
		refusal: 'Без возмещения'
	};
	const columns = [
		['received', 'Поступило'],
		['removed', 'Выбыло'],
		['purchases', 'Закупки'],
		['refunds', 'Возмещения'],
		['losses', 'Потери']
	] as const;
	const signed = (value: number) => (value > 0 ? '+' : '') + formatMoney(value);
	const pieces = (value: number) =>
		(value > 0 ? '+' : value < 0 ? '−' : '') + ru.stock.pieces(Math.abs(value));
	const queryKey = $derived(JSON.stringify(query));
	let summary = $state.raw<Pick<StockReport, 'totals' | 'open_returns'> | null>(null);
	let reversing = $state.raw<StockReportRow | null>(null);
	let reason = $state('');
	let stale = $state(false);
	const list = createPagedList<StockReportRow, StockReportFilter>(async (filter, signal) => {
		const { totals, open_returns, items, total } = await stockReport(filter, signal);
		if (!signal?.aborted && !filter.offset) summary = { totals, open_returns };
		return { items, total };
	});
	const denied = $derived(list.error?.status === 403 || list.error?.status === 401);

	function load() {
		summary = null;
		reversing = null;
		list.load(query);
	}
	$effect(() => {
		void queryKey;
		untrack(load);
	});
	$effect(() => {
		const stop = watchListChanges('stock', () => list.refresh(), 300);
		return () => {
			stop();
			list.dispose();
		};
	});

	function canReverse(row: StockReportRow) {
		return (
			row.can_reverse &&
			app.can('stock_edit') &&
			(!row.cash || (app.can('cash_view') && app.can('cash_manage')))
		);
	}
	function ask(row: StockReportRow) {
		reason = '';
		stale = false;
		reversing = row;
	}
	function onconflict() {
		stale = true;
		list.refresh();
		return 'Позиция изменилась. Закройте окно и проверьте операцию ещё раз.';
	}
</script>

<div class="stock-report" class:narrow={display.narrow} class:phone={display.phone}>
	{#if list.error}
		<Callout tone="danger"
			>{errorReason(list.error)}
			{#snippet actions()}<Button size="sm" onclick={load}>{ru.common.retry}</Button>{/snippet}
		</Callout>
	{/if}
	{#if summary && !denied}
		{@const pending = summary.open_returns}
		<section aria-label="Итоги склада">
			<Card padding="none">
				<dl class="totals">
					{#each columns as [key, name] (key)}
						{@const value = summary.totals[key]}
						<div>
							<dt>{name}</dt>
							<dd
								class="num"
								class:loss={key === 'losses' && value !== null && value > 0}
								class:positive={key === 'refunds' && value !== null && value > 0}
							>
								{value === null
									? '—'
									: key === 'received' || key === 'removed'
										? ru.stock.pieces(value)
										: formatMoney(value)}
							</dd>
						</div>
					{/each}
				</dl>
			</Card>
			{#if Object.values(summary.totals).includes(null)}
				<Callout tone="warning"
					>Итог с прочерком слишком велик для показа с точностью до копейки. Сузьте период или
					выберите точку. Все операции доступны ниже.</Callout
				>
			{/if}
			<p class="scope">
				Операции вне заказов с учётом отмен. Пересчёты и перемещения видны в истории запчасти.
			</p>
		</section>

		{#if pending.length}
			<Card padding="sm">
				<Section title="Открытые возвраты" icon={Clock3} region>
					{#snippet actions()}<span class="muted">За всё время · {pending.length}</span>{/snippet}
					<ul>
						{#each pending as entry (entry.id)}
							<li
								class="pending"
								use:rowMenu={(target) =>
									reportMenu(target, {
										stock: { run: () => goto(resolve(stockItemHref(entry.stock_item_id))) }
									})}
							>
								<div data-report-cell>
									<a data-menu-column="item" href={resolve(stockItemHref(entry.stock_item_id))}
										>{entry.item_name}</a
									>
									<span class="muted" data-menu-column="reference"
										>№{entry.id} · {formatFull(entry.created_at)} · {entry.point}</span
									>
								</div>
								{#if entry.note}<span data-report-cell data-menu-column="note">{entry.note}</span
									>{/if}
								<strong class="num" data-report-cell>
									<span data-menu-column="quantity">{ru.stock.pieces(entry.quantity)}</span>
									·
									<span data-menu-column="total"
										>{formatMoney(entry.unit_price * entry.quantity)}</span
									>
								</strong>
							</li>
						{/each}
					</ul>
				</Section>
			</Card>
		{/if}
		{#if list.rows.length}
			<Card padding="sm">
				<Section title="Операции за период" icon={PackageOpen} region>
					{#snippet actions()}<span class="muted num">{list.total}</span>{/snippet}
					<ul>
						{#each list.rows as row (row.id)}
							<!-- svelte-ignore a11y_no_noninteractive_tabindex (у удалённой позиции нет ссылки) -->
							<li
								class="event"
								tabindex={row.deleted && !canReverse(row) ? 0 : -1}
								use:rowMenu={(target) =>
									reportMenu(target, {
										stock: !row.deleted && {
											run: () => goto(resolve(stockItemHref(row.stock_item_id)))
										}
									})}
							>
								<div data-report-cell>
									{#if row.deleted}
										<strong data-menu-column="item">{row.item_name}</strong>
										<span class="muted">Позиция удалена</span>
									{:else}
										<a data-menu-column="item" href={resolve(stockItemHref(row.stock_item_id))}
											>{row.item_name}</a
										>
									{/if}
									<span class="muted" data-menu-column="reference"
										>Арт. {row.stock_item_id} · {row.point}</span
									>
								</div>
								<div data-report-cell>
									<strong data-menu-column="kind"
										>{row.reverses_id ? 'Отмена №' + row.reverses_id + ' · ' : ''}{kinds[
											row.kind
										]}{row.settles_id ? ' · возврат №' + row.settles_id : ''}</strong
									>
									<span class="muted" data-menu-column="operation"
										>№{row.id} · {formatFull(row.created_at)} · {row.employee}</span
									>
									{#if row.note}<span data-menu-column="note">{row.note}</span>{/if}
								</div>
								<div class="numbers" data-report-cell>
									<strong class="num" data-menu-column="delta">
										{row.delta ? pieces(row.delta) : 'Без движения'}
									</strong>
									<span class="muted num">
										<span data-menu-column="quantity">{ru.stock.pieces(row.quantity)}</span>
										× <span data-menu-column="price">{formatMoney(row.unit_price)}</span>
									</span>
								</div>
								<div class="numbers" data-report-cell>
									{#if row.cash}
										<span class="num" class:positive={row.cash > 0}>
											Касса <span data-menu-column="cash">{signed(row.cash)}</span>
										</span>
									{/if}
									{#if row.loss}
										<span class="num" class:loss={row.loss > 0}>
											Потери <span data-menu-column="loss">{formatMoney(row.loss)}</span>
										</span>
									{/if}
									{#if !row.loss && !row.cash}
										<span class="muted" data-menu-column="payment">Без оплаты</span>
									{/if}
								</div>
								{#if canReverse(row)}
									<Button
										size="sm"
										variant="ghost"
										icon={Undo2}
										aria-label={'Отменить операцию №' + row.id}
										onclick={() => ask(row)}>Отменить</Button
									>
								{/if}
							</li>
						{/each}
					</ul>
					{#if list.rows.length < list.total}
						<Button busy={list.loading} onclick={() => list.loadMore()}>Показать ещё</Button>
					{/if}
				</Section>
			</Card>
		{:else if !list.loading}
			<EmptyState icon={PackageOpen} title="За этот период складских операций нет" />
		{/if}
	{:else if list.loading}
		<Skeleton height="8rem" radius="md" />
	{/if}
</div>

{#if reversing && !denied && canReverse(reversing)}
	{@const row = reversing}
	<StockWriteDialog
		bind:open={
			() => reversing !== null,
			(open) => {
				if (!open) reversing = null;
			}
		}
		itemId={row.stock_item_id}
		title={'Отменить операцию №' + row.id + '?'}
		icon={Undo2}
		label="Подтвердить отмену"
		danger
		allowed={!stale && !!reason.trim()}
		command={() => ({
			version: row.version,
			note: reason.trim(),
			operation: { kind: 'reverse', operation_id: row.id }
		})}
		ondone={load}
		{onconflict}
		oncheck={load}
	>
		{#snippet children(locked)}
			<div class="original">
				<strong>{row.item_name} · {row.point}</strong>
				<span>{kinds[row.kind]} · {formatFull(row.created_at)}</span>
				{#if row.note}<span>{row.note}</span>{/if}
			</div>
			<Callout tone="warning">
				Сегодня появится обратная запись. Исходная операция останется в журнале.
				{#if row.delta < 0}Детали вернутся без ячейки.{:else if row.delta > 0}На точке должно
					хватать деталей без ячейки.{/if}
				{#if row.settles_id}Возврат №{row.settles_id} снова откроется.{/if}
				{#if row.kind === 'supplier_return'}Открытый возврат будет отменён.{/if}
			</Callout>
			<div class="effects">
				{#if row.delta}<div>Остаток <strong class="num">{pieces(-row.delta)}</strong></div>{/if}
				{#if row.cash}<div>Касса <strong class="num">{signed(-row.cash)}</strong></div>{/if}
				{#if row.loss}<div>Потери <strong class="num">{signed(-row.loss)}</strong></div>{/if}
			</div>
			<TextInput
				label="Причина отмены"
				maxlength={500}
				required
				disabled={locked}
				bind:value={reason}
			/>
		{/snippet}
	</StockWriteDialog>
{/if}

<style>
	.stock-report {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.totals {
		display: grid;
		grid-template-columns: repeat(5, minmax(0, 1fr));
		margin: 0;
	}
	.totals > div {
		padding: var(--space-3);
	}
	.narrow .totals {
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
	.phone .totals {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.phone .totals > div:last-child {
		grid-column: 1/-1;
	}
	dd {
		margin: var(--space-1) 0 0;
		font-size: var(--text-xl);
		font-weight: 600;
		line-height: var(--leading-tight);
	}
	.scope {
		margin: var(--space-2) 0 0;
	}
	dt,
	.scope,
	.muted {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.positive {
		color: var(--success-text);
	}
	.loss {
		color: var(--warning-text);
	}
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
	}
	li {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-3) 0;
		align-items: center;
		border-top: 1px solid var(--border);
	}
	li:last-child {
		padding-bottom: var(--space-1);
	}
	.event {
		grid-template-columns: minmax(0, 1.2fr) minmax(0, 1.55fr) minmax(0, 0.85fr) minmax(0, 1fr) 8rem;
	}
	.narrow .event {
		grid-template-columns: repeat(2, minmax(0, 1fr));
		align-items: start;
	}
	.phone .event {
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
	}
	li > div,
	.original,
	.effects {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.effects > div {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-1);
	}
	.pending {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
	}
	a {
		font-weight: 600;
		color: var(--accent-text);
		text-decoration: none;
	}
	a:hover {
		text-decoration: underline;
	}
	.numbers {
		text-align: right;
	}
	.narrow .numbers {
		text-align: left;
	}
	.phone .numbers {
		flex-direction: row;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-3);
	}
</style>
