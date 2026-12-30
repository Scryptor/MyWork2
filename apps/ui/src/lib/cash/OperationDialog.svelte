<script lang="ts" module>
	import type { CashLine } from '$api/CashLine';
	import type { WarrantyRefund } from '$api/WarrantyRefund';
	import type { CashShift } from '$api/CashShift';
	export type Action = { point: number } & (
		| { kind: 'income' | 'expense' | 'transfer' | 'open_shift' }
		| { kind: 'opening'; unspecified?: boolean }
		| { kind: 'refund' | 'reverse'; source: CashLine }
		| { kind: 'warranty_refund'; expected: WarrantyRefund }
		| { kind: 'close_shift'; shift: CashShift }
	);
</script>

<script lang="ts">
	import { untrack } from 'svelte';
	import type { CashCommand } from '$api/CashCommand';
	import type { CashOperation } from '$api/CashOperation';
	import type { PaymentMethod } from '$api/PaymentMethod';
	import { app } from '#lib/app/context.svelte.js';
	import { listDictionary } from '#lib/api/catalogs.js';
	import { cashBook, postCash } from '#lib/api/cash.js';
	import { errorReason } from '#lib/api/client.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatDate, formatFull } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { paymentMethods } from '#lib/ui/payment-methods.js';
	import { newDraftKey } from '#lib/intake/draft.js';
	import { sessionGuard, uncertainWrite } from '#lib/orders/write-context.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import DateInput from '#lib/ui/DateInput.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { kinds, methods } from './view.js';

	let {
		action,
		today,
		ondone,
		onlegacy,
		onclose
	}: {
		action: Action;
		today: string;
		ondone: (operation: CashOperation) => void;
		onlegacy?: (point: number | null) => void;
		onclose: () => void;
	} = $props();
	// Параметры, показанные при открытии, остаются основанием подтверждения.
	const initial = untrack(() => action);
	const kind = initial.kind;
	const source = 'source' in initial ? initial.source : null;
	const shift = 'shift' in initial ? initial.shift : null;
	const warranty = initial.kind === 'warranty_refund' ? initial.expected : null;
	const available = warranty?.paid ?? (kind === 'refund' ? source?.refundable : undefined);
	const movement = kind === 'expense' || kind === 'income';
	const dated = movement || kind === 'opening' || kind === 'transfer';
	const reason = kind === 'reverse' || available !== undefined;
	const count = kind === 'opening' || kind === 'open_shift' || kind === 'close_shift';
	const cancelRefund = kind === 'reverse' && source?.kind === 'refund';
	const titles: Record<Action['kind'], string> = {
		income: 'Приход',
		expense: 'Расход',
		transfer: 'Перемещение',
		opening: 'Начальный остаток',
		refund: 'Вернуть деньги',
		warranty_refund: 'Вернуть деньги за предыдущий ремонт',
		reverse: cancelRefund ? 'Отменить возврат' : 'Отменить операцию',
		open_shift: 'Открыть смену',
		close_shift: 'Закрыть смену'
	};
	const submitLabels = {
		...titles,
		warranty_refund: 'Вернуть деньги',
		income: 'Записать приход',
		expense: 'Записать расход',
		transfer: 'Переместить',
		opening: 'Сохранить остаток'
	};
	const openingOptions = [...paymentMethods, { value: 'unknown' as const, label: methods.unknown }];
	const points = $derived([
		{ value: 0, label: ru.order.noPoint },
		...app.activePoints.map((p) => ({ value: p.id, label: p.name }))
	]);
	const fixedPoint = $derived(
		app.points.find((p) => p.id === initial.point)?.name ?? ru.order.noPoint
	);
	let open = $state(true);
	let point = $state<number | null>(
		untrack(() =>
			initial.point === 0 || app.activePoints.some((p) => p.id === initial.point)
				? initial.point
				: null
		)
	);
	let target = $state<number | null>(null);
	let day = $state<string | null>(untrack(() => today));
	let invalidDay = $state(false);
	let amount = $state<number | null>(available ?? null);
	let invalidAmount = $state(false);
	let method = $state<PaymentMethod>(warranty?.payments[0]?.method ?? source?.method ?? 'cash');
	let openingMethod = $state<PaymentMethod | 'unknown'>(
		initial.kind === 'opening' && initial.unspecified ? 'unknown' : 'cash'
	);
	let unspecified = $state(0);
	let note = $state('');
	let contact = $state('');
	let category = $state<string | null>(null);
	let categories = $state<{ value: string; label: string }[]>([]);
	let expected = $state<number | null>(null);
	let loadError = $state('');
	let reload = $state(0);
	let busy = $state(false);
	let error = $state('');
	let uncertain = $state.raw<CashCommand | null>(null);
	const locked = $derived(busy || !!uncertain);
	const allowed = $derived.by(() => {
		if (busy) return false;
		if (uncertain) return true;
		if (reason && !note.trim()) return false;
		if (kind === 'reverse') return true;
		if (kind !== 'close_shift' && point === null) return false;
		if (dated && (!day || invalidDay || day > today)) return false;
		if (amount === null || invalidAmount || amount < 0 || (!count && amount === 0)) return false;
		if (kind === 'opening' && (expected === null || amount === expected)) return false;
		if (kind === 'transfer' && (target === null || target === point)) return false;
		if (movement && !category) return false;
		return !loadError;
	});

	$effect(() => {
		if (!movement) return;
		void reload;
		let active = true;
		loadError = '';
		listDictionary(kind === 'income' ? 'cash_income' : 'cash_expense').then(
			(values) => {
				if (!active) return;
				categories = values.map((v) => ({ label: v.value, value: v.value }));
				if (!values.length)
					loadError = 'Нет доступных статей. Добавьте их в настройках справочников.';
			},
			(e) => {
				if (active) loadError = errorReason(e);
			}
		);
		return () => {
			active = false;
		};
	});
	$effect(() => {
		if (kind !== 'opening') return;
		void reload;
		const chosen = openingMethod;
		const when = day;
		const id = point;
		expected = null;
		unspecified = 0;
		loadError = '';
		if (!when || invalidDay || when > today || id === null) return;
		const controller = new AbortController();
		cashBook({ from: when, to: when, point_id: id, limit: 1 }, controller.signal).then(
			(result) => {
				if (controller.signal.aborted) return;
				expected = result.by_method.find((row) => row.key === chosen)?.totals.opening ?? 0;
				unspecified = result.by_method.find((row) => row.key === 'unknown')?.totals.opening ?? 0;
			},
			(e) => {
				if (!controller.signal.aborted) loadError = errorReason(e);
			}
		);
		return () => controller.abort();
	});

	function operation(): CashOperation {
		const id = point ?? 0;
		const value = amount ?? 0;
		switch (initial.kind) {
			case 'income':
			case 'expense':
				return {
					kind: initial.kind,
					point_id: id,
					day: day ?? today,
					method,
					amount: value,
					category: category ?? '',
					contact,
					note
				};
			case 'transfer':
				return {
					kind: 'transfer',
					point_id: id,
					target_point_id: target ?? 0,
					day: day ?? today,
					method,
					amount: value,
					note
				};
			case 'opening':
				return {
					kind: 'opening',
					point_id: id,
					day: day ?? today,
					method: openingMethod === 'unknown' ? null : openingMethod,
					expected: expected ?? 0,
					counted: value,
					note
				};
			case 'warranty_refund':
				return {
					kind: 'warranty_refund',
					expected: initial.expected,
					point_id: id,
					method,
					amount: value,
					note
				};
			case 'refund':
				return {
					kind: 'refund',
					entry_id: initial.source.id,
					point_id: id,
					method,
					expected: initial.source.refundable,
					amount: value,
					note
				};
			case 'reverse':
				return { kind: 'reverse', entry_id: initial.source.id, note };
			case 'open_shift':
				return { kind: 'open_shift', point_id: id, counted: value, note };
			case 'close_shift':
				return {
					kind: 'close_shift',
					entry_id: initial.shift.entry_id,
					expected: initial.shift.expected,
					counted: value,
					note
				};
		}
	}

	$effect(() => submitShortcut(() => void submit()));
	const sameSession = sessionGuard();
	function active() {
		if (!open) return false;
		if (sameSession()) return true;
		open = false;
		onclose();
		return false;
	}
	async function submit() {
		if (!allowed || !active()) return;
		error = '';
		busy = true;
		const command = uncertain ?? { request_key: newDraftKey(), operation: operation() };
		try {
			await postCash(command);
			if (active()) ondone(command.operation);
		} catch (e) {
			if (!active()) return;
			// Отказ при повторе ничего не говорит о результате исходной записи.
			if (uncertain || uncertainWrite(e)) {
				if (uncertain) error = errorReason(e);
				uncertain = command;
			} else {
				error = errorReason(e);
				if (kind === 'opening') reload++;
			}
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title={titles[kind]} dismissible={!busy && !uncertain} {onclose}>
	<div class="form">
		{#if warranty}
			<div class="source">
				<strong>Исходный заказ № {warranty.order_id}</strong>
				{#each warranty.payments as payment (payment.entry_id)}
					<div>
						<span>{formatDate(payment.day)} · {methods[payment.method]}</span>
						<strong class="num">{formatMoney(payment.available)}</strong>
					</div>
				{/each}
				{#if warranty.payments.length > 1}
					<p>Возврат начнётся с последней оплаты. Выберите один способ выплаты на всю сумму.</p>
				{/if}
			</div>
			{#if amount && !invalidAmount}
				<Callout tone="warning">
					Уступка по заказу № {warranty.order_id} увеличится на {formatMoney(amount)}. Выручка после
					возврата — {formatMoney(warranty.paid - amount)}. Долга не будет.
				</Callout>
			{/if}
			<p>Запишите фактическую выплату. Программа не переводит деньги клиенту.</p>
		{:else if source}
			<div class="source">
				<strong>{kinds[source.kind]} № {source.id} · {formatDate(source.day)}</strong>
				<span
					>{source.point}{source.target_point ? ' → ' + source.target_point : ''} · {methods[
						source.method ?? 'unknown'
					]} · {formatMoney(Math.abs(source.amount))}</span
				>
				{#if source.order_id}<span>Заказ № {source.order_id} · {source.contact}</span>{/if}
				{#if source.category}<span>{source.category} · {source.contact}</span>{/if}
			</div>
			{#if kind === 'refund'}
				<Callout tone="warning"
					>Можно вернуть до {formatMoney(source.refundable)}. Сумма «Оплачено» уменьшится. Если
					выданный заказ оплачен не полностью, проверьте долг в заказе.</Callout
				>
			{:else}
				<Callout tone="warning"
					>{#if cancelRefund && source.warranty_order_id}
						Уступка по заказу № {source.order_id} уменьшится на {formatMoney(
							Math.abs(source.amount)
						)}.
					{/if}
					{cancelRefund ? 'Сумма «Оплачено» увеличится. ' : ''}В кассе появится встречная запись за
					сегодня. Исходная операция останется в журнале.</Callout
				>
			{/if}
		{/if}
		{#if kind === 'open_shift' || kind === 'close_shift'}
			<strong>{fixedPoint}</strong>
			{#if shift}
				<div class="source">
					<span>Открытие · {formatFull(shift.opened_at)} {shift.employee}</span>
					<div>При открытии <strong class="num">{formatMoney(shift.opening)}</strong></div>
					<div>
						Движение наличных <strong class="num"
							>{formatMoney(shift.expected - shift.opening)}</strong
						>
					</div>
					<div>Ожидается <strong class="num">{formatMoney(shift.expected)}</strong></div>
				</div>
			{/if}
			<p>
				В смену входят наличные, записанные после её открытия, включая операции задним числом.
				Пересчёт не изменит остаток кассы.
			</p>
		{:else if kind !== 'reverse'}
			<div class="pair">
				<Select
					label={kind === 'transfer' ? 'Откуда' : 'Точка'}
					bind:value={
						() => point,
						(value) => {
							point = value;
							if (target === value) target = null;
						}
					}
					items={points}
					required
					disabled={locked}
				/>
				{#if kind === 'transfer'}
					<Select
						label="Куда"
						bind:value={target}
						items={points.filter((p) => p.value !== point)}
						required
						disabled={locked}
					/>
				{:else if dated}
					<DateInput
						label={kind === 'opening' ? 'На начало дня' : 'Дата'}
						bind:value={day}
						bind:invalid={invalidDay}
						max={today}
						required
						disabled={locked}
					/>
				{/if}
			</div>
			{#if kind === 'transfer'}
				<DateInput
					label="Дата"
					bind:value={day}
					bind:invalid={invalidDay}
					max={today}
					required
					disabled={locked}
				/>
			{/if}
			{#if kind === 'opening'}
				<Select
					label="Способ оплаты"
					items={openingOptions}
					bind:value={() => openingMethod, (value) => (openingMethod = value ?? 'cash')}
					disabled={locked}
				/>
			{:else}
				<SegmentedControl
					label="Способ оплаты"
					options={paymentMethods}
					bind:value={method}
					disabled={locked}
				/>
			{/if}
		{/if}
		{#if kind === 'opening'}
			{#if onlegacy}
				<Button
					disabled={locked || amount !== null || invalidAmount || !!note}
					onclick={() => onlegacy?.(point)}
				>
					Предоплаты из MyWork 2
				</Button>
			{/if}
			{#if unspecified !== 0}
				<Callout tone="warning">
					Остаток без способа оплаты на начало дня составляет {formatMoney(unspecified)}. Проверьте
					корректировки за этот день и позже, чтобы не вычесть одну сумму дважды.
				</Callout>
			{/if}
			<p>
				Остаток к началу дня по выбранному способу <strong class="num"
					>{expected === null ? '…' : formatMoney(expected)}</strong
				>. В кассу попадёт только разница, без изменения прихода и расхода.
			</p>
		{/if}
		{#if kind !== 'reverse'}
			<MoneyInput
				label={kind === 'opening'
					? 'Фактический остаток'
					: count
						? 'Наличные по пересчёту'
						: 'Сумма'}
				bind:value={amount}
				bind:invalid={invalidAmount}
				max={available}
				rangeError={available !== undefined
					? `Введите сумму до ${formatMoney(available)}`
					: undefined}
				required
				disabled={locked}
			/>
		{/if}
		{#if count && amount !== null && !invalidAmount && (shift || expected !== null)}
			{@const difference = amount - (shift?.expected ?? expected ?? 0)}
			<Callout tone={difference ? 'warning' : 'success'}
				>{shift ? 'Расхождение' : 'Корректировка'}
				<strong class="num">{formatMoney(difference)}</strong></Callout
			>
		{/if}
		{#if movement}
			<Select
				label="Статья"
				items={categories}
				bind:value={category}
				required
				disabled={locked || !categories.length}
			/>
			<TextInput label="Контрагент" bind:value={contact} maxlength={500} disabled={locked} />
		{/if}
		<Textarea
			label={reason ? 'Причина' : 'Примечание'}
			bind:value={note}
			required={reason}
			maxlength={500}
			disabled={locked}
		/>
		{#if loadError}
			<Callout tone="danger"
				>{loadError}{#snippet actions()}<Button onclick={() => reload++}>Повторить</Button
					>{/snippet}</Callout
			>
		{/if}
		{#if uncertain}
			<Callout tone="warning"
				>Сервер не подтвердил запись. Повторите этот же запрос, чтобы проверить результат без
				дубликата, или закройте окно и сверьтесь с журналом.</Callout
			>
		{/if}
		{#if error}
			<Callout tone="danger">{error}</Callout>
		{/if}
	</div>
	{#snippet footer()}
		<Button disabled={busy} onclick={onclose}
			>{uncertain ? (warranty ? 'Закрыть' : 'Сверить журнал') : 'Отмена'}</Button
		>
		<Button
			variant={reason ? 'danger' : 'primary'}
			disabled={!allowed}
			{busy}
			onclick={() => void submit()}>{uncertain ? 'Повторить запрос' : submitLabels[kind]}</Button
		>
	{/snippet}
</Dialog>

<style>
	.form,
	.source {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.pair {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-3);
	}
	:global([data-width='xs']) .pair {
		grid-template-columns: minmax(0, 1fr);
	}
	.source {
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface-2);
		gap: var(--space-1);
		overflow-wrap: anywhere;
	}
	.source div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
	}
	p {
		margin: 0;
		color: var(--text-2);
	}
</style>
