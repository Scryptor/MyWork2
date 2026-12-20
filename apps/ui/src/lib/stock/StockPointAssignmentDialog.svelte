<script lang="ts">
	import { onMount } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import type { ServicePoint } from '$api/ServicePoint';
	import type { StockListQuery } from '$api/StockListQuery';
	import { errorReason } from '#lib/api/client.js';
	import { assignStockPoint } from '#lib/api/stock.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { countLabel } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import { uncertainWrite } from '#lib/orders/write-context.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import { createStockList } from './list.svelte.js';
	import { balanceRows } from './places.js';

	let {
		points,
		query,
		onsaved,
		onclose
	}: {
		points: ServicePoint[];
		query: StockListQuery;
		onsaved: () => void;
		onclose: () => void;
	} = $props();

	const limit = 500;
	const list = createStockList();
	const targets = $derived(
		points.filter((p) => !p.archived).map((p) => ({ value: p.id, label: p.name }))
	);
	let target = $state<number | null>(null);
	let busy = $state(false);
	let failed = $state('');
	let retryWrite = $state('');
	const selected = new SvelteSet<number>();
	const choices = $derived(
		list.rows
			.slice(0, limit)
			.map((row) => ({
				row,
				quantity: balanceRows(row).find((b) => b.service_point_id === null)?.unplaced ?? 0
			}))
			.filter((c) => c.quantity > 0)
	);
	const checked = $derived(choices.filter((c) => selected.has(c.row.id)));
	const amount = $derived(checked.reduce((sum, c) => sum + c.quantity, 0));
	const all = $derived(choices.length > 0 && checked.length === choices.length);
	const error = $derived(
		failed ||
			(list.error && (!list.rows.length || !uncertainWrite(list.error)) ? list.error.message : '')
	);

	function load() {
		selected.clear();
		failed = '';
		retryWrite = '';
		list.load({ ...query, service_point_id: 0, unplaced_only: true, out_of_stock: undefined });
	}
	onMount(() => {
		if (targets.length === 1) target = targets[0]!.value;
		load();
		return list.dispose;
	});

	function selectAll(value: boolean) {
		selected.clear();
		if (value) for (const { row } of choices) selected.add(row.id);
	}

	$effect(() => submitShortcut(() => void submit()));
	async function submit() {
		if (busy || list.loading || error || !target || !amount) return;
		retryWrite = '';
		busy = true;
		try {
			await assignStockPoint({
				service_point_id: target,
				items: checked.map(({ row }) => ({ id: row.id, version: row.version }))
			});
			onsaved();
		} catch (e) {
			if (uncertainWrite(e)) retryWrite = errorReason(e);
			else failed = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog
	open
	title="Указать точку хранения"
	description="Выберите точку для остатков без точки и без ячейки. Детали в шкафах и на других точках останутся на своих местах."
	size="lg"
	dismissible={!busy}
	{onclose}
>
	{#if error}
		<Callout tone="danger"
			>{error}
			{#snippet actions()}
				<Button size="sm" onclick={load}>{ru.stock.distribution.reload}</Button>
			{/snippet}
		</Callout>
	{:else if list.loading && !list.rows.length}
		<Skeleton />
	{:else if !choices.length}
		<p>
			В этом списке нет остатков без точки и без ячейки. Для деталей в ячейках укажите точку у шкафа
			на карте.
		</p>
	{:else}
		<Select label="Куда назначить" items={targets} bind:value={target} disabled={busy} />
		<div class="choices">
			<Checkbox
				label={`Выбрать все показанные · ${choices.length} из ${list.total}`}
				bind:checked={() => all, selectAll}
				indeterminate={!!checked.length && !all}
				disabled={busy || list.loading}
			/>
			{#each choices as { row, quantity } (row.id)}
				<div class="line">
					<Checkbox
						label={row.display_name}
						hint={ru.stock.article(row.id)}
						disabled={busy}
						bind:checked={
							() => selected.has(row.id),
							(v) => {
								if (v) selected.add(row.id);
								else selected.delete(row.id);
							}
						}
					/>
					<span class="num">{ru.stock.pieces(quantity)}</span>
				</div>
			{/each}
			{#if retryWrite}
				<Callout tone="danger"
					>{retryWrite}
					{#snippet actions()}
						<Button size="sm" disabled={!amount || !target} onclick={submit}
							>{ru.common.retry}</Button
						>
					{/snippet}
				</Callout>
			{:else if list.error}
				<Callout tone="danger"
					>{list.error.message}
					{#snippet actions()}
						<Button size="sm" disabled={busy} onclick={() => list.loadMore()}
							>{ru.common.retry}</Button
						>
					{/snippet}
				</Callout>
			{:else if list.rows.length < list.total}
				{#if list.rows.length < limit}
					<Button onclick={() => list.loadMore()} disabled={busy} busy={list.loading}
						>Показать ещё</Button
					>
				{:else}
					<p>
						За один раз можно назначить до {limit} позиций. Для остальных откройте окно ещё раз или уточните
						поиск.
					</p>
				{/if}
			{/if}
		</div>
	{/if}
	{#snippet footer()}
		{#if amount && !error}
			<span class="total">{countLabel(checked.length, ru.stock.forms)}</span>
		{/if}
		<Button disabled={busy} onclick={onclose}>{ru.common.cancel}</Button>
		{#if choices.length && !error && !retryWrite}
			<Button
				variant="primary"
				{busy}
				disabled={!amount || !target || list.loading}
				onclick={submit}
			>
				Назначить {ru.stock.pieces(amount)}
			</Button>
		{/if}
	{/snippet}
</Dialog>

<style>
	.choices {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin-top: var(--space-4);
	}
	.line {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-3);
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
		overflow-wrap: anywhere;
	}
	.num {
		flex: none;
		font-weight: 500;
	}
	p,
	.total {
		color: var(--text-2);
	}
	.total {
		margin-right: auto;
	}
</style>
