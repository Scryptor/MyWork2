<script lang="ts" module>
	import type { StockOpenReturn } from '$api/StockOpenReturn';
	export type StockAction = { step: -1 | 1; point: number } | { pending: StockOpenReturn };
</script>

<script lang="ts">
	import { untrack } from 'svelte';
	import PackageMinus from '@lucide/svelte/icons/package-minus';
	import PackagePlus from '@lucide/svelte/icons/package-plus';
	import PackageCheck from '@lucide/svelte/icons/package-check';
	import type { PaymentMethod } from '$api/PaymentMethod';
	import type { StockOperation } from '$api/StockOperation';
	import { errorReason } from '#lib/api/client.js';
	import { getStockItem } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { methods } from '#lib/cash/view.js';
	import { formatFull } from '#lib/format/date.js';
	import { formatMoney, MAX_MONEY_KOPECKS } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Callout from '#lib/ui/Callout.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { balanceText as b } from './balance-text.js';
	import type { StockEditor } from './editor.svelte.js';
	import { MAX_STOCK_PRICE, MAX_STOCK_QUANTITY, STOCK_FIELDS } from './fields.js';
	import { balanceRows, pointName, reducedCells } from './places.js';
	import StockWriteDialog from './StockWriteDialog.svelte';

	let {
		open = $bindable(true),
		editor,
		action,
		ondone
	}: {
		open: boolean;
		editor: StockEditor;
		action: StockAction;
		ondone: (point: number) => void;
	} = $props();

	const initial = untrack(() => action);
	const pending = 'pending' in initial ? initial.pending : null;
	const adding = 'step' in initial && initial.step === 1;
	const title = pending ? 'Закрыть возврат' : adding ? 'Поступление' : 'Списание';
	const icon = pending ? PackageCheck : adding ? PackagePlus : PackageMinus;
	const payments = (['cash', 'card', 'transfer'] as const).map((value) => ({
		value,
		label: methods[value]
	}));
	const supported = $derived(app.stockOperationsSupported);
	const canBuy = $derived(supported && app.can('cash_view') && app.can('cash_manage'));
	const canRefund = $derived(supported && app.can('cash_view') && app.can('cash'));
	const choices = $derived([
		...app.points.filter((p) => !p.archived).map((p) => ({ value: p.id, label: p.name })),
		{ value: 0, label: ru.stock.map.noPoint }
	]);
	const recount = { value: 'recount', label: 'Пересчёт' } as const;
	const reasons = $derived.by(() => {
		if (!supported) return [recount];
		if (adding)
			return canBuy
				? [recount, { value: 'purchase' as const, label: 'Оплаченная закупка' }]
				: [recount];
		return [
			{ value: 'damage' as const, label: 'Брак' },
			{ value: 'loss' as const, label: 'Утеря' },
			{ value: 'supplier_return' as const, label: 'Возврат поставщику' },
			recount
		];
	});
	const waiting = { value: 'pending', label: 'Ждём деньги или замену' } as const;
	const outcomes = $derived([
		...(pending
			? [
					{ value: 'replacement' as const, label: 'Получена замена' },
					{ value: 'refusal' as const, label: 'Без возмещения' }
				]
			: [waiting]),
		...(canRefund ? [{ value: 'refund' as const, label: 'Деньги получены' }] : [])
	]);

	let snapshot = $state.raw(untrack(() => editor.item));
	let point = $state('point' in initial ? initial.point : initial.pending.point_id);
	let reason = $state<(typeof reasons)[number]['value']>(untrack(() => reasons[0]!.value));
	let result = $state<(typeof outcomes)[number]['value'] | null>(pending ? null : 'pending');
	let quantity = $state(pending?.quantity ?? 1);
	let invalidQuantity = $state(false);
	let price = $state<number | null>(pending?.unit_price ?? untrack(() => snapshot.price));
	let invalidPrice = $state(false);
	let invalidAmount = $state(false);
	let method = $state<PaymentMethod>('cash');
	let note = $state('');
	let staleReturn = $state(false);

	const isReturn = $derived(!!pending || reason === 'supplier_return');
	const counting = $derived(!pending && reason === 'recount');
	const purchase = $derived(!pending && reason === 'purchase');
	const refund = $derived(isReturn && result === 'refund');
	const paid = $derived(purchase || refund);
	const cost = $derived(quantity * (price ?? 0));
	// Пока сотрудник не указал фактическую сумму, подставляем стоимость всей партии.
	// Введённый платёж не меняем при уточнении количества или цены.
	let enteredAmount = $state<number | null>();
	const amount = $derived(
		enteredAmount !== undefined
			? enteredAmount
			: !invalidQuantity && cost <= MAX_MONEY_KOPECKS
				? cost
				: null
	);
	const row = $derived(balanceRows(snapshot).find((r) => (r.service_point_id ?? 0) === point));
	const before = $derived(row?.quantity ?? 0);
	const delta = $derived(
		pending ? (result === 'replacement' ? quantity : 0) : adding ? quantity : -quantity
	);
	const after = $derived(before + delta);
	const fromCells = $derived(-delta - (row?.unplaced ?? 0));
	const loss = $derived(
		purchase || counting || (isReturn && result !== 'refusal' && !refund)
			? 0
			: Math.max(0, cost - (refund ? (amount ?? 0) : 0))
	);
	const overflow = $derived(snapshot.quantity + delta > MAX_STOCK_QUANTITY);
	const allowed = $derived(
		!staleReturn &&
			!invalidQuantity &&
			choices.some((c) => c.value === point) &&
			quantity > 0 &&
			after >= 0 &&
			!overflow &&
			(pending ? supported : reasons.some((r) => r.value === reason)) &&
			(!isReturn || outcomes.some((r) => r.value === result)) &&
			(counting || (!invalidPrice && price !== null && price >= 0 && price <= MAX_STOCK_PRICE)) &&
			(!paid || (!invalidAmount && amount !== null && amount > 0 && amount <= MAX_MONEY_KOPECKS))
	);
	const label = $derived(
		pending
			? 'Закрыть возврат'
			: counting
				? 'Сохранить остаток'
				: purchase
					? 'Записать закупку'
					: isReturn
						? 'Вернуть поставщику'
						: 'Списать'
	);

	function operation(): StockOperation {
		const payment = { amount: amount ?? 0, method };
		if (pending) {
			const return_id = pending.id;
			if (result === 'refund') return { kind: 'refund', return_id, payment };
			if (result === 'replacement' || result === 'refusal') return { kind: result, return_id };
			throw new Error('Выберите результат возврата');
		}
		const lot = { point_id: point, quantity, unit_price: price ?? 0 };
		switch (reason) {
			case 'damage':
			case 'loss':
				return { kind: reason, lot };
			case 'purchase':
				return { kind: reason, lot, payment };
			case 'supplier_return':
				return refund ? { kind: 'supplier_refund', lot, payment } : { kind: reason, lot };
			case 'recount':
				throw new Error('Пересчёт проводится без оплаты');
		}
	}
	function command() {
		const version = snapshot.version;
		if (counting)
			return {
				version,
				service_point_id: point,
				quantity: after,
				restock_threshold: row?.restock_threshold ?? null
			};
		return { version, operation: operation(), note: note.trim() };
	}
	function onconflict() {
		const followPrice = !invalidPrice && price === snapshot.price && enteredAmount === undefined;
		snapshot = editor.item;
		if (pending) {
			staleReturn = true;
			return 'Позиция изменилась. Закройте окно и проверьте список возвратов.';
		}
		if (followPrice) price = snapshot.price;
		return b.changed;
	}
	async function refresh() {
		const ed = editor;
		try {
			ed.receive(await getStockItem(ed.item.id));
		} catch (e) {
			toast.show({ message: errorReason(e), tone: 'danger' });
		}
	}
</script>

<StockWriteDialog
	bind:open
	{editor}
	itemId={snapshot.id}
	{title}
	{icon}
	{label}
	{allowed}
	{command}
	ondone={() => ondone(point)}
	{onconflict}
	oncheck={() => void refresh()}
>
	{#snippet children(locked)}
		<div class="subject">
			<strong>{snapshot.display_name}</strong>
			{#if !adding}<span>{point ? pointName(app.points, point) : ru.stock.map.noPoint}</span>{/if}
		</div>
		{#if pending}
			<div class="source">
				<span>Возврат №{pending.id} · {formatFull(pending.created_at)}</span>
				<strong
					>{ru.stock.pieces(quantity)} × {formatMoney(pending.unit_price)} = {formatMoney(
						cost
					)}</strong
				>
				{#if pending.note}<span>{pending.note}</span>{/if}
			</div>
		{:else}
			{#if adding}
				<Select
					label="Точка"
					items={choices}
					disabled={locked}
					bind:value={
						() => point,
						(v) => {
							if (v !== null) point = v;
						}
					}
				/>
			{/if}
			{#if reasons.length > 1}
				<Select
					label="Причина"
					items={reasons}
					disabled={locked}
					bind:value={
						() => reason,
						(v) => {
							if (v !== null && v !== reason) {
								reason = v;
								result = 'pending';
								invalidAmount = false;
								enteredAmount = undefined;
							}
						}
					}
				/>
			{:else}
				<p>
					Пересчёт. {supported
						? 'Для оплаты закупки нужно право на управление кассой.'
						: 'Обновите сервер, чтобы учитывать списания и оплату.'}
				</p>
			{/if}
			<div class:pair={!counting}>
				<QuantityInput
					label={STOCK_FIELDS.quantity}
					strict
					bind:invalid={invalidQuantity}
					min={1}
					max={Math.max(1, adding ? MAX_STOCK_QUANTITY - snapshot.quantity : before)}
					bind:value={quantity}
					disabled={locked || (!adding && !before)}
				/>
				{#if !counting}
					<MoneyInput
						label="Цена за штуку"
						bind:value={price}
						bind:invalid={invalidPrice}
						max={MAX_STOCK_PRICE}
						nullable={false}
						disabled={locked}
						rangeError={'Введите цену до ' + formatMoney(MAX_STOCK_PRICE)}
						help="Только для этой операции. Цена в карточке останется прежней."
					/>
				{/if}
			</div>
		{/if}
		{#if isReturn}
			{#if outcomes.length > 1}
				<Select
					label="Результат"
					items={outcomes}
					disabled={locked}
					bind:value={result}
					placeholder="Чем закончился возврат?"
				/>
			{:else}<p>{waiting.label}. Принять оплату может сотрудник с доступом к кассе.</p>{/if}
		{/if}
		{#if paid}
			<div class="payment">
				<MoneyInput
					label={purchase ? 'Оплачено' : 'Получено'}
					bind:value={() => amount, (value) => (enteredAmount = value)}
					bind:invalid={invalidAmount}
					required
					error={amount === 0 && !invalidAmount ? 'Укажите сумму больше нуля' : undefined}
					disabled={locked}
					placeholder="Сумма за партию"
				/>
				<SegmentedControl
					label="Способ оплаты"
					options={payments}
					bind:value={method}
					disabled={locked}
				/>
			</div>
		{/if}
		{#if !counting}
			<TextInput
				label={STOCK_FIELDS.note}
				bind:value={note}
				maxlength={500}
				disabled={locked}
				placeholder="Например, поставщик"
			/>
		{/if}
		{#if !counting && !price && !invalidPrice}
			<Callout tone="warning"
				>Стоимость не учтена.{pending
					? ' При передаче цена была нулевой.'
					: ' Если известна цена, укажите её для этой операции.'}</Callout
			>
		{/if}
		{#if after < 0 || overflow}
			<Callout tone="warning"
				>{after < 0
					? 'На точке недостаточно деталей.'
					: 'Превышен предел количества на складе.'}</Callout
			>
		{:else if !invalidQuantity}
			<div class="preview" aria-live="polite">
				<div>
					<span>Остаток</span><strong class="num">{before} → {ru.stock.pieces(after)}</strong>
				</div>
				{#if !pending && !counting && !invalidPrice && (quantity > 1 || paid)}
					<div><span>Стоимость</span><strong class="num">{formatMoney(cost)}</strong></div>
				{/if}
				<div>
					<span>Касса</span>
					<strong class="num"
						>{!paid
							? 'Без движения'
							: invalidAmount || !amount
								? '—'
								: purchase
									? formatMoney(-amount)
									: '+' + formatMoney(amount)}</strong
					>
				</div>
				{#if loss > 0 && !invalidPrice && (!paid || (!invalidAmount && amount))}
					<div class="loss">
						<span>Потери</span><strong class="num">{formatMoney(loss)}</strong>
					</div>
				{/if}
				{#if counting}<p>Изменится только остаток. Пересчёт останется в истории позиции.</p>
				{:else if isReturn && result === 'pending'}<p>
						Возврат останется в карточке до решения поставщика.
					</p>
				{:else if pending && result === 'replacement'}<p>
						Замена поступит на исходную точку без ячейки.
					</p>
				{:else if refund && loss > 0 && amount && !invalidAmount}<p>
						Возврат закроется. Разница войдёт в потери.
					</p>{/if}
			</div>
			{#if fromCells > 0}
				<Callout tone="warning">{b.reduce(reducedCells(snapshot, point, fromCells))}</Callout>
			{/if}
		{/if}
	{/snippet}
</StockWriteDialog>

<style>
	.subject,
	.source,
	.preview {
		display: grid;
		gap: var(--space-1);
	}
	.subject span,
	.source span,
	p {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.pair,
	.payment {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 10rem), 1fr));
		gap: var(--space-3);
		align-items: start;
	}
	.payment {
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: end;
	}
	:global([data-width='xs']) .payment {
		grid-template-columns: minmax(0, 1fr);
	}
	.preview,
	.source {
		background: var(--surface-2);
		border-radius: var(--radius-md);
		padding: var(--space-3);
		gap: var(--space-2);
	}
	.preview > div {
		display: flex;
		align-items: baseline;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-1) var(--space-3);
	}
	.loss {
		color: var(--warning-text);
	}
</style>
