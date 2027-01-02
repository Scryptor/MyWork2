<script lang="ts">
	import type { CashLine } from '$api/CashLine';
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { cashMenu, cashOperation } from '#lib/context-menu/sections.js';
	import type { Action } from './OperationDialog.svelte';
	import ReceiptText from '@lucide/svelte/icons/receipt-text';
	import Undo2 from '@lucide/svelte/icons/undo-2';
	import HandCoins from '@lucide/svelte/icons/hand-coins';
	import { formatDate, formatFull, formatPaymentTime } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import { methods, operationLabel, type cashAccess } from './view.js';
	let {
		rows,
		total,
		scope,
		access,
		filtered = false,
		loading,
		onmore,
		onorder,
		onemployee,
		onaction
	}: {
		rows: readonly CashLine[];
		total: number;
		scope: number | null;
		access: ReturnType<typeof cashAccess>;
		filtered?: boolean;
		loading: boolean;
		onmore?: () => void;
		onorder: (id: number) => void;
		onemployee?: (employee: string) => void;
		onaction: (a: Action) => void;
	} = $props();
	const signed = (n: number) => (n > 0 ? '+' : '') + formatMoney(n);
	const isShift = (row: CashLine) => row.kind === 'shift_open' || row.kind === 'shift_close';
	const rowTabIndex = (row: CashLine) =>
		row.order_id === null && !cashOperation(row, access) ? 0 : -1;
	function menu(row: CashLine) {
		const point = scope;
		const operation = cashOperation(row, access);
		const snapshot = { ...row };
		return {
			...cashMenu(row, access, { onorder, onaction, onemployee, scope }),
			valid() {
				const current = rows.find((item) => item.id === snapshot.id);
				return (
					!!current &&
					scope === point &&
					access.view &&
					cashOperation(current, access) === operation &&
					(Object.keys(snapshot) as (keyof CashLine)[]).every(
						(key) => current[key] === snapshot[key]
					)
				);
			}
		};
	}
</script>

{#snippet actions(row: CashLine)}
	{@const operation = cashOperation(row, access)}
	{#if operation === 'refund'}
		<IconButton
			icon={HandCoins}
			label="Вернуть деньги"
			onclick={() => onaction({ kind: 'refund', point: row.point_id, source: row })}
		/>
	{:else if operation === 'reverse'}
		<IconButton
			icon={Undo2}
			label={row.kind === 'refund' ? 'Отменить возврат' : 'Отменить операцию'}
			onclick={() => onaction({ kind: 'reverse', point: row.point_id, source: row })}
		/>
	{/if}
{/snippet}

{#snippet description(row: CashLine)}
	<strong>{operationLabel(row)}</strong>
	{#if row.category}<span>{row.category}</span>{/if}
	{#if row.warranty_order_id}<small>По гарантии № {row.warranty_order_id}</small>{/if}
	{#if row.related_id !== null}<small>К операции № {row.related_id}</small>{/if}
	{#if row.estimated}<small class="estimated">Точка по заказу</small>{/if}
	{#if row.counted !== null}
		<span>Пересчитано <b class="num">{formatMoney(row.counted)}</b></span>
		{#if row.expected !== null}
			<small>Ожидалось {formatMoney(row.expected)}</small>
			{#if row.kind === 'shift_close'}
				<small class:estimated={row.counted !== row.expected}
					>Расхождение {signed(row.counted - row.expected)}</small
				>
			{/if}
		{/if}
	{/if}
{/snippet}

{#snippet reference(row: CashLine)}
	{#if row.order_id !== null}
		{@const id = row.order_id}
		<button type="button" class="order" onclick={() => onorder(id)}>Заказ № {id}</button>
	{/if}
	{#if row.contact}<span>{row.contact}</span>{/if}
	{#if row.note}<small>{row.note}</small>{/if}
{/snippet}

{#snippet where(row: CashLine)}
	<span>{row.point}{row.target_point !== null ? ' → ' + row.target_point : ''}</span>
	<small>{row.employee || 'Без входа'}</small>
	{#if row.received_by && row.received_by !== row.employee}<small>Принял {row.received_by}</small
		>{/if}
{/snippet}

{#snippet amount(row: CashLine)}
	{@const neutral = row.target_point_id !== null && scope === null}
	{#if isShift(row)}
		<small>Пересчёт</small>
	{:else}
		<strong
			class="num"
			class:positive={!neutral && row.amount > 0}
			class:negative={!neutral && row.amount < 0}
		>
			{neutral ? formatMoney(Math.abs(row.amount)) : signed(row.amount)}
		</strong>
		<small>{methods[row.method ?? 'unknown']}</small>
		{#if neutral}<small>Внутри сети</small>{/if}
	{/if}
{/snippet}

{#snippet when(row: CashLine)}
	<span class="num"
		>{formatDate(row.day)}{row.payment_time ? ' ' + formatPaymentTime(row.payment_time) : ''}</span
	>
	<small title={`Внесено ${formatFull(row.created_at)}`}>№ {row.id}</small>
{/snippet}

{#if rows.length === 0}
	<EmptyState
		icon={ReceiptText}
		title={filtered ? 'Нет операций по выбранным фильтрам' : 'Нет операций за выбранный период'}
		description="Проверьте точку и фильтры. Оплаты заказов появляются здесь автоматически."
	/>
{:else if display.narrow}
	<ul class="compact" aria-label="Операции кассы">
		{#each rows as row (row.id)}
			<!-- svelte-ignore a11y_no_noninteractive_tabindex (Shift+F10 в строке без кнопок) -->
			<li tabindex={rowTabIndex(row)} use:rowMenu={() => menu(row)}>
				<div class="compact-top">
					<div>{@render when(row)}</div>
					<div class="amount">{@render amount(row)}</div>
				</div>
				<div class="compact-main">
					<div class="lines">
						{@render description(row)}{@render reference(row)}{@render where(row)}
					</div>
					{@render actions(row)}
				</div>
			</li>
		{/each}
	</ul>
{:else}
	<div class="journal">
		<table aria-label="Операции кассы">
			<thead>
				<tr
					><th>Дата и №</th><th>Операция и статья</th><th>Заказ и контрагент</th><th
						>Точка и сотрудник</th
					><th class="amount">Сумма и способ</th><th aria-label="Действия"></th></tr
				>
			</thead>
			<tbody>
				{#each rows as row (row.id)}
					<tr tabindex={rowTabIndex(row)} use:rowMenu={() => menu(row)}>
						<td>{@render when(row)}</td>
						<td>{@render description(row)}</td>
						<td>{@render reference(row)}</td>
						<td>{@render where(row)}</td>
						<td class="amount">{@render amount(row)}</td>
						<td class="action">{@render actions(row)}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
{/if}
{#if onmore && rows.length < total}
	<div class="more">
		<Button onclick={onmore} busy={loading}>Показать ещё · {rows.length} из {total}</Button>
	</div>
{/if}

<style>
	.journal,
	.compact {
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
	}
	table {
		width: 100%;
		border-spacing: 0;
		table-layout: fixed;
	}
	th,
	td {
		padding: var(--space-2) var(--space-3);
		text-align: left;
		overflow-wrap: anywhere;
		vertical-align: top;
	}
	th {
		font-weight: 500;
		vertical-align: middle;
		background: var(--surface-2);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	th:first-child {
		width: 17%;
		border-radius: var(--radius-md) 0 0 0;
	}
	th:last-child {
		width: var(--space-12);
		border-radius: 0 var(--radius-md) 0 0;
	}
	td {
		border-top: 1px solid var(--border);
	}
	tr:hover td {
		background: var(--surface-2);
	}
	td > *,
	.lines > *,
	.compact-top > * > * {
		display: block;
	}
	small {
		color: var(--text-3);
		font-size: var(--text-sm);
		white-space: pre-line;
	}
	strong,
	b {
		font-weight: 600;
	}
	.action {
		padding: var(--space-1-5) var(--space-1);
		text-align: center;
		vertical-align: middle;
	}
	.amount {
		text-align: right;
	}
	.amount strong {
		font-size: var(--text-lg);
	}
	.positive {
		color: var(--success-text);
	}
	.negative {
		color: var(--danger-text);
	}
	.estimated {
		color: var(--warning-text);
	}
	.order {
		font: inherit;
		font-weight: 600;
		cursor: pointer;
		background: none;
		border: 0;
		padding: 0;
		color: var(--accent-text);
	}
	.order:hover {
		text-decoration: underline;
	}
	.more {
		text-align: center;
	}
	.compact {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		padding: var(--space-3);
		overflow-wrap: anywhere;
	}
	li + li {
		border-top: 1px solid var(--border);
	}
	.compact-main,
	.compact-top {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.compact-top {
		margin-bottom: var(--space-2);
	}
	.lines {
		min-width: 0;
	}
</style>
