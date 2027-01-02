<script lang="ts">
	import type { Snippet } from 'svelte';
	import Plus from '@lucide/svelte/icons/plus';
	import Wallet from '@lucide/svelte/icons/wallet';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import type { Order } from '$api/Order';
	import type { SettlementAction } from '$api/SettlementAction';
	import type { OrderPayment } from '$api/OrderPayment';
	import { errorReason } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import {
		formatDate,
		formatDayMonth,
		formatPaymentTime,
		parseLocalDateTime
	} from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Section from '#lib/ui/Section.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { MasterList } from './masters.js';
	import PaymentDialog from './PaymentDialog.svelte';
	import SettlementDialog from './SettlementDialog.svelte';
	import { isDebt, needsReview, settlementBalance } from './view.js';
	import {
		paymentsReady,
		type ResolveSettlement,
		type OrderPaymentsState
	} from './payments.svelte.js';

	let {
		order,
		payments,
		masters,
		canEdit,
		canEditOrder = false,
		onresolve,
		onprepare,
		pending = false,
		prepayment,
		total: gross,
		children
	}: {
		order: Order;
		payments: OrderPaymentsState | null;
		masters: MasterList;
		canEdit: boolean;
		canEditOrder?: boolean;
		onresolve?: ResolveSettlement;
		onprepare?: () => Promise<boolean>;
		pending?: boolean;
		prepayment: boolean;
		total: number | null;
		children?: Snippet;
	} = $props();
	const t = ru.order.payments;
	const linked = $derived(new Set(payments?.payments.map((p) => p.reversal_of)));
	const labels = ru.settlement;
	// Запись платежа меняет расчёт без новой версии. Правка самой цены меняет версию заказа.
	const settlement = $derived(
		payments && (payments.orderVersion ?? order.version) >= order.version
			? (payments.settlement ?? order.settlement)
			: order.settlement
	);
	const buyout = $derived(settlement?.kind === 'buyout');
	const cash = $derived(canEdit && order.deleted_at === null);
	const editable = $derived(
		cash &&
			!buyout &&
			order.device?.warranty_state !== 'pending' &&
			order.device?.warranty_state !== 'covered'
	);
	const total = $derived(gross === null ? null : gross - (settlement?.waiver ?? 0));
	const paid = $derived(paymentsReady(payments) ? payments.paid : null);
	const balance = $derived(settlementBalance(total, paid, settlement));
	const debt = $derived(isDebt(settlement, balance));
	const review = $derived(
		settlement?.kind === 'review' || (paid !== null && needsReview(settlement, balance))
	);
	const historical = $derived(settlement?.kind === 'historical');
	// Если после переноса расчёт менялся по прежним правилам, история неоднозначна.
	const needsOrderEdit = $derived(
		!settlement?.can_verify ||
			settlement.kind === 'previous' ||
			(settlement.kind === 'review' && settlement.decision_id === null)
	);
	const canResolve = $derived(
		cash && !prepayment && !!onresolve && !!settlement && (canEditOrder || !needsOrderEdit)
	);
	const ready = $derived(!pending && gross !== null && paid !== null);
	// Суммы и версия фиксируются при открытии. Подтверждение относится к показанным данным.
	let dialog = $state.raw<{
		kind: SettlementAction;
		version: number;
		paid: number;
		gross: number;
		decisionId: number | null;
		buyout: number;
	} | null>(null);
	function begin(kind: SettlementAction) {
		if (
			!canResolve ||
			pending ||
			!settlement ||
			paid === null ||
			(gross === null && kind !== 'cancel_buyout')
		)
			return;
		dialog = {
			kind,
			version: order.version,
			paid,
			gross: gross ?? 0,
			decisionId: settlement.decision_id,
			buyout: settlement.buyout
		};
	}
	let accepting = $state(false);
	let preparing = $state(false);
	export function openPayment(asPrepayment: boolean) {
		if (
			asPrepayment !== prepayment ||
			!editable ||
			!payments ||
			paid === null ||
			(!prepayment && pending)
		)
			return;
		void accept();
	}
	async function accept() {
		if (preparing) return;
		if (prepayment && onprepare) {
			preparing = true;
			try {
				if (!(await onprepare()) || !prepayment || !editable || paid === null) return;
			} finally {
				preparing = false;
			}
		}
		accepting = true;
	}
	let selected = $state<OrderPayment | null>(null);
	const dateText = (day: string) =>
		parseLocalDateTime(day)?.year === serverClock.now().year
			? formatDayMonth(day)
			: formatDate(day);

	async function remove() {
		if (!selected || !payments) return;
		try {
			await payments.remove(selected.id);
		} catch (e) {
			toast.show({ message: t.removeFailed(errorReason(e)), tone: 'danger' });
		}
	}
</script>

<Section title={ru.order.money} icon={Wallet} help={ru.help.order.payments} region>
	{#snippet actions()}
		{#if editable && payments}
			<Button
				size="sm"
				icon={Plus}
				busy={preparing}
				disabled={preparing || paid === null || (!prepayment && pending)}
				onclick={() => void accept()}>{prepayment ? t.addPrepayment : t.add}</Button
			>
		{/if}
	{/snippet}
	{@render children?.()}
	<div class="order-total num" role="status" aria-label={ru.order.orderTotal}>
		{#if settlement?.waiver}
			<div class="muted">{labels.waiver} {formatMoney(settlement.waiver)}</div>
		{/if}
		<div class="total">
			<span>{ru.order.orderTotal}</span>
			<strong>{total === null ? '—' : formatMoney(total)}</strong>
		</div>
		<div class="balance">
			{#if payments && paid !== null}
				{#if paid === payments.prepayment}
					<span>{ru.intake.prepayment} {formatMoney(paid)}</span>
				{:else}
					<span>{t.paid} {formatMoney(paid)}</span>
				{/if}
			{:else}
				<span>{t.paid} —</span>
			{/if}
			{#if !historical && !buyout}
				<span class="due">
					{review
						? labels.remaining
						: balance !== null && balance < 0
							? t.overpaid
							: debt
								? ru.reports.debt
								: ru.order.toPay}
					<strong
						>{balance === null ? '—' : formatMoney(review ? balance : Math.abs(balance))}</strong
					>
				</span>
			{/if}
		</div>
		{#if payments && paid !== null && payments.prepayment > 0 && payments.prepayment < paid}
			<div class="muted">{t.includingPrepayment(formatMoney(payments.prepayment))}</div>
		{/if}
	</div>
	{#if settlement && !prepayment}
		{#if historical}
			<Callout tone="info">{labels.historical}</Callout>
		{:else if review}
			<Callout tone="warning" title={labels.review}>
				{gross === null ? labels.noPrice : labels.reviewHint}
				{#if settlement.can_verify && settlement.decision_id !== null}
					<div class="num">{labels.verified} {formatMoney(settlement.verified_debt)}</div>
					<div class="num">{labels.paidAtReview} {formatMoney(settlement.verified_paid)}</div>
				{/if}
			</Callout>
		{:else if settlement.kind === 'previous'}
			<p class="muted">{labels.previous}</p>
		{:else if settlement.kind === 'verified_history'}
			<p class="muted">{labels.verified} {formatMoney(settlement.verified_debt)}</p>
		{:else if buyout}
			<Callout tone="info" title={labels.buyout}
				>{labels.payout} <strong class="num">{formatMoney(settlement.buyout)}</strong></Callout
			>
		{/if}
		{#if settlement.reason}<p class="muted reason">{labels.reason} — {settlement.reason}</p>{/if}
		{#if canResolve}
			<div class="actions">
				{#if buyout}
					<Button
						size="sm"
						disabled={paid === null || pending}
						onclick={() => begin('cancel_buyout')}>{labels.cancel}</Button
					>
				{:else if settlement.can_verify}
					<Button size="sm" disabled={!ready} onclick={() => begin('verify_history')}
						>{historical ? labels.collect : labels.recheck}</Button
					>
				{:else if gross !== null && paid !== null && gross > paid}
					{#if settlement.kind !== 'collectible'}
						<Button size="sm" disabled={!ready} onclick={() => begin('collectible')}
							>{labels.collect}</Button
						>
					{/if}
					{#if settlement.kind !== 'waived' || review}
						<Button size="sm" disabled={!ready} onclick={() => begin('waived')}
							>{labels.waive}</Button
						>
					{/if}
				{:else if review && ready}
					<Button size="sm" onclick={() => begin('waived')}>{labels.close}</Button>
				{/if}
			</div>
		{/if}
	{/if}
	{#if payments?.notice}
		<Callout tone="info">{payments.notice}</Callout>
	{/if}
	{#if payments?.error}
		<p class="error" role="alert">{payments.error}</p>
		<div>
			<Button size="sm" busy={payments.loading} onclick={() => void payments?.load()}
				>{ru.common.retry}</Button
			>
		</div>
	{:else if !payments?.loaded}
		<p class="muted" aria-busy="true">{ru.common.loading}</p>
	{:else if payments.payments.length}
		<ul aria-label={t.title}>
			{#each payments.payments as p (p.id)}
				<li>
					<span class="num"
						>{#if p.reversal_of != null}{p.amount < 0 ? 'Возврат' : 'Отмена возврата'} ·
						{/if}<time datetime={p.day}
							>{dateText(p.day)}{p.payment_time
								? ' ' + formatPaymentTime(p.payment_time)
								: ''}</time
						>
						· <strong>{formatMoney(p.amount)}</strong>{p.received_by ? ' · ' + p.received_by : ''} · {t
							.methods[p.payment_method ?? 'unknown']}</span
					>
					{#if editable && p.reversal_of == null && !linked.has(p.id)}
						<IconButton
							size="sm"
							icon={Trash2}
							label={t.remove}
							disabled={payments.isRemoving(p.id)}
							onclick={() => (selected = p)}
						/>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
</Section>
{#if dialog && payments && onresolve}
	{@const current = payments}
	<SettlementDialog
		{...dialog}
		orderId={order.id}
		{onresolve}
		onrefresh={() => current.load()}
		onclose={() => (dialog = null)}
	/>
{/if}
{#if editable && payments}
	{@const current = payments}
	<PaymentDialog
		{prepayment}
		bind:open={accepting}
		{order}
		{masters}
		balance={historical || (review && settlement?.can_verify) ? null : balance}
		paid={payments.orderVersion === undefined ? undefined : paid}
		decisionId={settlement?.decision_id ?? null}
		history={!!settlement?.can_verify}
		verifying={payments.verifying}
		onverify={async () => {
			await current.load();
			return current.error;
		}}
		onaccept={(input) => current.add(input)}
	/>
	<ConfirmDialog
		bind:open={
			() => selected !== null,
			(open) => {
				if (!open) selected = null;
			}
		}
		title={t.remove}
		description={selected
			? t.removeQuestion(formatMoney(selected.amount), dateText(selected.day))
			: ''}
		confirmLabel={t.confirm}
		onconfirm={remove}
	/>
{/if}

<style>
	p,
	ul {
		margin: 0;
	}
	ul {
		padding: 0;
		list-style: none;
	}
	li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		overflow-wrap: anywhere;
		font-size: var(--text-sm);
		color: var(--text-2);
		padding-block: var(--space-1);
	}
	li + li {
		border-top: 1px solid var(--border);
	}
	li strong {
		color: var(--text);
		font-weight: 500;
	}
	.order-total {
		margin-top: var(--space-1);
		padding: var(--space-3) var(--space-4);
		background: var(--surface-2);
		border-radius: var(--radius-md);
	}
	.reason {
		overflow-wrap: anywhere;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.actions:empty {
		display: none;
	}
	.total,
	.balance {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		justify-content: space-between;
		align-items: baseline;
	}
	.total {
		font-size: var(--text-lg);
		font-weight: 600;
	}
	.total strong {
		color: var(--accent-text);
		font-size: var(--text-xl);
	}
	.balance {
		border-top: 1px solid var(--border);
		margin-top: var(--space-2);
		padding-top: var(--space-2);
		color: var(--text-2);
	}
	.due {
		color: var(--text);
	}
	.order-total strong {
		font-weight: 600;
	}
	.muted {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.error {
		color: var(--danger-text);
	}
</style>
