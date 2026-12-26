<script lang="ts">
	import { untrack } from 'svelte';
	import type { OrderListItem } from '$api/OrderListItem';
	import type { IssueRequest } from '$api/IssueRequest';
	import type { PaymentMethod } from '$api/PaymentMethod';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatTime, paymentTime } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import PaymentFields from '#lib/ui/PaymentFields.svelte';
	import PaymentPoint from '#lib/cash/PaymentPoint.svelte';
	import { paymentPoint } from '#lib/cash/view.js';
	import { app } from '#lib/app/context.svelte.js';
	import { remaining } from './view.js';

	let {
		open = $bindable(false),
		status,
		items,
		canCash,
		onopen,
		isIssued = () => false,
		onchoose
	}: {
		open: boolean;
		status: string;
		items: readonly OrderListItem[];
		canCash: boolean;
		onopen?: (id: number) => void;
		isIssued?: (statusId: number) => boolean;
		onchoose: (stamp: boolean, requests: ReadonlyMap<number, IssueRequest>) => void;
	} = $props();

	type Row = {
		order: OrderListItem;
		issued: boolean;
		due: number | null;
		amount: number | null;
		method: PaymentMethod | null;
		point: number | null;
		time: string;
		invalid: boolean;
		collectible: boolean;
	};

	const t = ru.bulk;
	let rows = $state<Row[]>([]);
	$effect.pre(() => {
		if (!open) return;
		untrack(() => {
			const time = formatTime(serverClock.now());
			rows = items.map((order) => ({
				order,
				issued: isIssued(order.status_id),
				due: remaining(order, order.paid),
				amount: null,
				method: null,
				point: null,
				time,
				collectible: false,
				invalid: false
			}));
		});
	});

	function left(r: Row) {
		return (r.due ?? 0) - (canCash ? (r.amount ?? 0) : 0);
	}
	function setAmount(row: Row, amount: number | null) {
		row.amount = amount;
		row.collectible = false;
	}
	function resolved(row: Row) {
		return left(row) <= 0 || row.collectible;
	}
	const active = $derived(rows.filter((r) => !r.issued && r.order.settlement?.kind !== 'buyout'));
	const ready = $derived(active.filter(resolved));
	const received = $derived(canCash ? ready.reduce((sum, r) => sum + (r.amount ?? 0), 0) : 0);
	const due = $derived(ready.reduce((sum, r) => sum + Math.max(left(r), 0), 0));
	const invalid = $derived(
		(!ready.length && !rows.some((r) => r.issued && r.order.settlement?.kind !== 'buyout')) ||
			(canCash && active.some((r) => r.invalid || (r.amount && !paymentTime(r.time))))
	);
	// У пропущенного заказа платёж не проводится. Выбор способа не меняет итоги группы.
	const disabled = $derived(invalid || (canCash && ready.some((r) => r.amount && !r.method)));

	function choose(stamp: boolean) {
		if (!open || disabled) return;
		const requests = new Map<number, IssueRequest>(
			ready.map((r) => {
				const request: IssueRequest = { expected_paid: r.order.paid };
				if (left(r) > 0) request.settlement = { kind: 'collectible' };
				if (canCash && r.amount && r.method) {
					request.payment = r.amount;
					request.payment_method = r.method;
					Object.assign(request, paymentPoint(app.cashSupported, r.point));
					request.payment_time = paymentTime(r.time);
				}
				return [r.order.id, request];
			})
		);
		open = false;
		onchoose(stamp, requests);
	}

	$effect(() => {
		if (open) return submitShortcut(() => choose(true));
	});
</script>

<Dialog bind:open title={t.issuedDateTitle} size="lg">
	<p>{t.issuedDateText(status, countLabel(items.length, t.forms))}</p>
	{#if active.length}
		<p>{canCash ? t.paidHint : ru.order.noCashHint}</p>
		{#if canCash}<p>{t.individual}</p>{/if}
	{/if}
	{#each rows as row (row.order.id)}
		{@const id = row.order.id}
		<section role="group" aria-label={t.order(id)}>
			<strong>№ {id} · {row.order.client_name}</strong>
			{#if row.order.settlement?.kind === 'buyout'}
				<p>{ru.order.issueOutcomes.buyout}. {t.individual}</p>
			{:else if row.issued}
				<p>{t.alreadyIssued}</p>
			{:else}
				<div class="line">
					{#if canCash}
						<MoneyInput
							label={t.payment(id)}
							bind:value={() => row.amount, (value) => setAmount(row, value)}
							bind:invalid={
								() => row.invalid,
								(invalid) => {
									row.invalid = invalid;
									if (invalid) row.collectible = false;
								}
							}
							max={row.due === null ? undefined : Math.max(0, row.due)}
							disabled={row.due !== null && row.due <= 0}
							rangeError={t.paidLimit}
							placeholder="0"
						/>
						{#if row.due !== null && row.due > 0}
							<Button
								size="sm"
								onclick={() => {
									setAmount(row, row.due);
									row.invalid = false;
								}}>{t.takeRest}</Button
							>
						{/if}
					{/if}
					<p class="num">
						{row.due === null
							? ru.order.payments.noTotal
							: left(row) < 0
								? ru.order.toRefund(formatMoney(-left(row)))
								: `${ru.order.payments.remaining} ${row.invalid ? '—' : formatMoney(left(row))}`}
					</p>
				</div>
				{#if canCash && row.amount && !row.invalid}
					<PaymentFields
						bind:method={row.method}
						bind:time={row.time}
						methodRequired={resolved(row)}
					/>
					<PaymentPoint
						bind:point={row.point}
						fallback={row.order.details?.pickup_point_id ?? row.order.service_point_id}
					/>
				{/if}
				{#if !row.invalid && left(row) > 0}
					<Checkbox
						label={ru.order.leaveDebt(formatMoney(left(row)))}
						bind:checked={row.collectible}
					/>
					{#if !row.collectible}<p class="warning">{t.unresolved}</p>{/if}
				{/if}
			{/if}
			{#if onopen && (!row.issued || row.order.settlement?.kind === 'buyout')}
				<Button
					size="sm"
					variant="ghost"
					onclick={() => {
						open = false;
						onopen?.(id);
					}}>{t.openOrder(id)}</Button
				>
			{/if}
		</section>
	{/each}
	{#if active.length}
		<div class="totals num" aria-live="polite">
			{#if canCash}<strong>{t.take} {invalid ? '—' : formatMoney(received)}</strong>{/if}
			<strong>{t.stillDue} {invalid ? '—' : formatMoney(due)}</strong>
			{#if active.some((row) => row.due === null)}<p>{t.unknownBalance}</p>{/if}
		</div>
	{/if}
	{#snippet footer()}
		<Button onclick={() => (open = false)}>{ru.common.cancel}</Button>
		<Button {disabled} onclick={() => choose(false)}>{t.noStamp}</Button>
		<Button {disabled} variant="primary" shortcut="Mod+Enter" onclick={() => choose(true)}
			>{t.stampNow}</Button
		>
	{/snippet}
</Dialog>

<style>
	p {
		margin: 0;
		color: var(--text-2);
	}
	p + p {
		margin-top: var(--space-2);
	}
	.warning {
		color: var(--warning-text);
	}
	section {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
		overflow-wrap: anywhere;
	}
	.line,
	.totals {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: end;
	}
	.totals {
		justify-content: space-between;
		padding-top: var(--space-3);
	}
	.line p {
		margin-left: auto;
	}
</style>
