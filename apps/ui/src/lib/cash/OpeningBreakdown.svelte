<script lang="ts">
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import { cashMenu } from '#lib/context-menu/sections.js';
	import { untrack } from 'svelte';
	import ReceiptText from '@lucide/svelte/icons/receipt-text';
	import X from '@lucide/svelte/icons/x';
	import type { CashLine } from '$api/CashLine';
	import type { CashBook } from '$api/CashBook';
	import type { CashOpeningQuery } from '$api/CashOpeningQuery';
	import { cashOpening } from '#lib/api/cash.js';
	import { errorReason } from '#lib/api/client.js';
	import { createPagedList } from '#lib/app/paged-list.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import { methods, operationLabel } from './view.js';

	let {
		query,
		book,
		filtered,
		onorder,
		onclose,
		onrefresh
	}: {
		query: CashOpeningQuery;
		book: CashBook;
		filtered: boolean;
		onorder: (id: number, rows: () => CashLine[]) => void;
		onclose: () => void;
		onrefresh: () => void;
	} = $props();

	let changed = $state('');
	// Все страницы одного фонового чтения запрашиваются с общим сигналом.
	// У ручной дозагрузки свой сигнал, для неё важен итог уже показанного списка.
	const readingTotals = new WeakMap<AbortSignal, number>();
	let restarting = $state(false);
	const list = createPagedList<CashLine, CashOpeningQuery>(async (page, signal) => {
		const result = await cashOpening(page, signal);
		if (!signal?.aborted) {
			restarting = false;
			// Оплата и её отмена оставят сумму прежней, но сдвинут границы страниц.
			if (!page.offset && signal) readingTotals.set(signal, result.total);
			const expectedCount = (signal && readingTotals.get(signal)) ?? list.total;
			if (result.amount !== book.totals.opening) changed = 'Остаток изменился';
			else if (page.offset && result.total !== expectedCount) changed = 'Состав операций изменился';
		}
		return result;
	});
	const denied = $derived(list.error?.status === 401 || list.error?.status === 403);
	const title = $derived(`Из чего сложился остаток на ${formatDate(query.day)}`);
	$effect(() => {
		void book;
		// При том же остатке фоновое чтение обновляет все показанные страницы на месте.
		untrack(() => {
			if (list.rows.length && !changed && !denied && !restarting) list.refresh();
			else {
				changed = '';
				restarting = true;
				list.load(query);
			}
		});
	});
	$effect(() => () => list.dispose());
</script>

<section id="cash-opening" aria-label={title} class:narrow={display.narrow}>
	<header>
		<h2><ReceiptText size={18} aria-hidden="true" />{title}</h2>
		<IconButton icon={X} label="Свернуть расшифровку" onclick={onclose} />
	</header>
	{#if changed}
		<Callout tone="warning" title={changed}>
			Обновите сводку и расшифровку.
			{#snippet actions()}<Button onclick={onrefresh}>Обновить</Button>{/snippet}
		</Callout>
	{:else}
		{#if !denied && !restarting && list.rows.length}
			<p>
				Итого по всем операциям <strong class="num">{formatMoney(book.totals.opening)}</strong>.
				{#if list.rows.some((row) => row.method === null)}
					«Не указан» означает, что способ оплаты не записан.
				{/if}
			</p>
			<div class="scroll">
				<table aria-label="Операции в остатке">
					<thead>
						<tr>
							<th>Дата</th><th>Операция</th><th>Заказ</th><th>Точка</th><th>Способ оплаты</th><th
								class="amount">Сумма</th
							>
						</tr>
					</thead>
					<tbody>
						{#each list.rows as row (row.id)}
							<tr
								tabindex={row.order_id === null ? 0 : -1}
								use:rowMenu={() =>
									cashMenu(row, null, {
										onorder: (id) => onorder(id, () => list.rows)
									})}
							>
								<td class="num">{formatDate(row.day)}</td>
								<td
									>{operationLabel(row)}{#if row.category}<small>{row.category}</small>{/if}</td
								>
								<td>
									{#if row.order_id !== null}
										{@const id = row.order_id}
										<button type="button" onclick={() => onorder(id, () => list.rows)}
											>Заказ № {id}</button
										>
									{:else if !display.narrow}—{/if}
								</td>
								<td>{row.point}{row.target_point !== null ? ' → ' + row.target_point : ''}</td>
								<td>{methods[row.method ?? 'unknown']}</td>
								<td class="amount num" class:negative={row.amount < 0}>
									{row.amount > 0 ? '+' : ''}{formatMoney(row.amount)}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{:else if list.loading}
			<p role="status">Загружаем расшифровку…</p>
		{:else if !list.error}
			<p>Нет операций, повлиявших на остаток.</p>
		{/if}
		{#if list.error}
			<Callout tone="danger" title="Не удалось загрузить расшифровку">
				{errorReason(list.error)}
				{#snippet actions()}
					<Button
						onclick={() => (denied ? onrefresh() : restarting ? list.load(query) : list.loadMore())}
					>
						{ru.common.retry}
					</Button>
				{/snippet}
			</Callout>
		{:else if !restarting && list.rows.length < list.total}
			<div class="more">
				<Button busy={list.loading} onclick={() => list.loadMore()}
					>Показать ещё · {list.rows.length} из {list.total}</Button
				>
			</div>
		{/if}
		{#if !filtered && book.total === 0 && !list.error && !restarting && list.rows.length}
			<footer>За выбранный период операций нет. На конец периода осталось столько же.</footer>
		{/if}
	{/if}
</section>

<style>
	section {
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	header,
	h2 {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	header {
		justify-content: space-between;
		padding: var(--space-2) var(--space-3);
	}
	h2 {
		margin: 0;
		font-size: var(--text-lg);
	}
	h2 :global(svg) {
		color: var(--accent-text);
		flex: none;
	}
	p {
		margin: 0;
		padding: 0 var(--space-3) var(--space-3);
	}
	.scroll {
		max-height: min(45vh, 26rem);
		overflow: auto;
	}
	table {
		width: 100%;
		border-spacing: 0;
		table-layout: fixed;
	}
	td,
	th,
	footer,
	.more {
		text-align: left;
		border-top: 1px solid var(--border);
		padding: var(--space-2) var(--space-3);
	}
	th,
	footer {
		background: var(--surface-2);
		font-size: var(--text-sm);
		font-weight: 500;
		color: var(--text-2);
	}
	th {
		position: sticky;
		top: 0;
	}
	small {
		display: block;
		color: var(--text-3);
	}
	button {
		font: inherit;
		color: var(--accent-text);
		background: none;
		border: none;
		padding: 0;
		cursor: pointer;
	}
	button:hover {
		text-decoration: underline;
	}
	.amount {
		text-align: right;
		font-weight: 600;
	}
	.negative {
		color: var(--danger-text);
	}
	.more {
		text-align: center;
	}
	.narrow thead {
		display: none;
	}
	.narrow tr {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		padding: var(--space-2) var(--space-3);
		gap: var(--space-1);
		border-top: 1px solid var(--border);
	}
	.narrow td {
		border: none;
		padding: 0;
	}
	.narrow td:nth-child(3),
	.narrow td:nth-child(5) {
		text-align: right;
	}
	.narrow .amount {
		grid-area: 1 / 2;
	}
</style>
