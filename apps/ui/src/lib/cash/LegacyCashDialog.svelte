<script lang="ts">
	import { untrack } from 'svelte';
	import type { LegacyCashItem } from '$api/LegacyCashItem';
	import type { LegacyCashPoint } from '$api/LegacyCashPoint';
	import type { LegacyCashQuery } from '$api/LegacyCashQuery';
	import type { LegacyCashReview } from '$api/LegacyCashReview';
	import { legacyCashReview, resolveLegacyCash } from '#lib/api/cash.js';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { app } from '#lib/app/context.svelte.js';
	import { createPagedList } from '#lib/app/paged-list.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { sessionGuard, uncertainWrite } from '#lib/orders/write-context.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';

	let {
		pointId,
		points,
		onorder,
		onmanual,
		ondone,
		onclose
	}: {
		pointId: number;
		points: LegacyCashPoint[];
		onorder: (id: number, rows: LegacyCashItem[]) => void;
		onmanual: (point: number) => void;
		ondone: (result: LegacyCashReview) => void;
		onclose: () => void;
	} = $props();

	let open = $state(true);
	let point = $state(untrack(() => pointId));
	let result = $state.raw<LegacyCashReview | null>(null);
	let baseline = $state.raw<LegacyCashPoint[]>([]);
	let confirm = $state(false);
	let exclude = $state(false);
	let busy = $state(false);
	let failed = $state('');
	const sameSession = sessionGuard();
	const current = $derived(result?.points.find((p) => p.point_id === point));
	const active = $derived(point === 0 || app.activePoints.some((p) => p.id === point));
	const day = $derived(result?.day ? formatDate(result.day) : '');
	const choices = $derived(
		result?.points.map((p) => ({
			value: p.point_id,
			label: p.point + ' · ' + formatMoney(p.amount) + (p.pending ? ' · к сверке' : '')
		})) ?? []
	);

	const list = createPagedList<LegacyCashItem & { id: number }, LegacyCashQuery>(
		async (query, signal) => {
			const data = await legacyCashReview(query, signal);
			if (!signal?.aborted) {
				const next = data.points.find((p) => p.point_id === query.point_id);
				if (!next || (query.offset && next.revision !== current?.revision)) {
					throw new ApiError(409, 'conflict', 'Список предоплат изменился', null);
				}
				if (!query.offset) result = data;
			}
			return {
				total: data.total,
				items: data.items.map((row, index) => ({ ...row, id: (query.offset ?? 0) + index }))
			};
		}
	);
	function load(id: number) {
		confirm = false;
		failed = '';
		point = id;
		result = null;
		baseline = points;
		list.load({ point_id: id });
	}
	$effect(() => {
		untrack(() => load(pointId));
		return () => list.dispose();
	});
	$effect(() => {
		// Фоновое обновление не должно менять расчёт под рукой у сотрудника.
		if (!current || busy || failed || baseline === points) return;
		if (points.find((p) => p.point_id === point)?.revision !== current.revision) {
			confirm = false;
			failed = 'Данные сверки изменились. Проверьте новый расчёт.';
		}
	});

	function ask(deduct: boolean) {
		exclude = deduct;
		confirm = true;
	}
	async function submit() {
		if (!sameSession()) return onclose();
		if (busy || !current?.pending || (exclude && !current.can_exclude)) return;
		busy = true;
		try {
			const next = await resolveLegacyCash({
				point_id: point,
				revision: current.revision,
				exclude
			});
			if (!next?.points.some((p) => p.point_id === point && p.reviewed)) {
				throw new Error();
			}
			if (open && sameSession()) ondone(next);
			else onclose();
		} catch (e) {
			if (!open || !sameSession()) return onclose();
			failed = uncertainWrite(e)
				? 'Подтверждение не получено. Проверьте результат перед повторной сверкой.'
				: errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title="Сверка предоплат MyWork 2" size="lg" dismissible={!busy} {onclose}>
	<div class="review">
		{#if failed || list.error}
			<Callout tone="danger">{failed || errorReason(list.error)}</Callout>
			<Button onclick={() => load(point)}>Обновить сверку</Button>
		{:else if current}
			{#if choices.length > 1}
				<Select
					label="Точка"
					items={choices}
					bind:value={
						() => point,
						(value) => {
							if (value !== null && value !== point) load(value);
						}
					}
				/>
			{:else}
				<strong>{current.point}</strong>
			{/if}
			<dl>
				<div>
					<dt>Предоплаты из MyWork 2</dt>
					<dd class="num">{formatMoney(current.amount)}</dd>
				</div>
				<div>
					<dt>Остаток «Не указан» сейчас</dt>
					<dd class="num">{formatMoney(current.unknown)}</dd>
				</div>
				{#if current.pending && current.can_exclude}
					<div class="after">
						<dt>После вычета</dt>
						<dd class="num">{formatMoney(current.after)}</dd>
					</div>
				{/if}
			</dl>
			{#if current.pending && current.can_exclude}
				<p>
					Если эти деньги уже учтены, исключите их из кассы. Программа запишет корректировку на дату
					переноса, {day}. Авансы в заказах сохранятся.
				</p>
			{:else if current.pending}
				<Callout tone="warning"
					>Остаток мог измениться после переноса. Сверьте его вручную, чтобы не вычесть предоплаты
					дважды.</Callout
				>
			{:else}
				<p>
					{current.reviewed
						? 'Предоплаты этой точки уже сверены.'
						: 'По этой точке вычет не требуется.'} Перенос выполнен {day}.
				</p>
			{/if}
			{#if !active}
				<p>Чтобы исправить начальный остаток вручную, сначала восстановите точку из архива.</p>
			{/if}
			<table aria-label="Предоплаты по заказам">
				<thead><tr><th>Заказ</th><th>Дата</th><th>Аванс</th></tr></thead>
				<tbody>
					{#each list.rows as row (row.id)}
						<tr>
							<td
								><button type="button" onclick={() => onorder(row.order_id, list.rows)}
									>Заказ № {row.order_id}</button
								></td
							>
							<td>{formatDate(row.day)}</td>
							<td class="num">{formatMoney(row.amount)}</td>
						</tr>
					{/each}
				</tbody>
			</table>
			{#if list.rows.length < list.total}
				<Button busy={list.loading} onclick={() => list.loadMore()}
					>Показать ещё · {list.rows.length} из {list.total}</Button
				>
			{/if}
		{:else}
			<Skeleton height="7rem" radius="md" />
		{/if}
	</div>
	{#snippet footer()}
		{#if current && !failed && !list.error}
			{#if active}
				<Button variant="ghost" onclick={() => onmanual(point)}>Сверить вручную</Button>
			{/if}
			{#if current.pending}
				<Button disabled={list.loading} onclick={() => ask(false)}>Уже сверено</Button>
				{#if current.can_exclude}
					<Button variant="primary" disabled={list.loading} onclick={() => ask(true)}
						>Исключить из кассы</Button
					>
				{/if}
			{/if}
		{/if}
	{/snippet}
</Dialog>

{#if current && confirm}
	<ConfirmDialog
		bind:open={confirm}
		title={exclude ? 'Исключить предоплаты из кассы?' : 'Оставить остаток без изменений?'}
		description={exclude
			? current.point +
				' · ' +
				day +
				'. Из остатка «Не указан» вычтем ' +
				formatMoney(current.amount) +
				'. Останется ' +
				formatMoney(current.after) +
				'. Предоплаты в заказах сохранятся.'
			: current.point +
				'. Остаток «Не указан» сохранится (' +
				formatMoney(current.unknown) +
				'). Подсказка по этой точке исчезнет на всех рабочих местах.'}
		confirmLabel={exclude ? 'Подтвердить вычет' : 'Подтвердить сверку'}
		tone={exclude ? 'danger' : 'primary'}
		onconfirm={submit}
	/>
{/if}

<style>
	.review {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	p,
	dl,
	dd {
		margin: 0;
	}
	p,
	dt,
	th {
		color: var(--text-2);
	}
	dl {
		background: var(--surface-2);
		border-radius: var(--radius-md);
		border: 1px solid var(--border);
		padding: var(--space-2) var(--space-3);
	}
	dl div {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-1) var(--space-2);
		padding-block: var(--space-1);
	}
	dd {
		margin-inline-start: auto;
		font-weight: 600;
	}
	.after {
		border-top: 1px solid var(--border);
		margin-top: var(--space-1);
		padding-top: var(--space-2);
		color: var(--accent-text);
	}
	table {
		width: 100%;
		border-collapse: collapse;
	}
	button {
		font: inherit;
		color: var(--accent-text);
		background: none;
		padding: 0;
		border: none;
		cursor: pointer;
		text-align: left;
		min-height: var(--control-sm);
	}
	button:hover {
		text-decoration: underline;
	}
	th,
	td {
		text-align: left;
		border-bottom: 1px solid var(--border);
		padding: var(--space-2) var(--space-1);
	}
	th:last-child,
	td:last-child {
		text-align: right;
	}
</style>
