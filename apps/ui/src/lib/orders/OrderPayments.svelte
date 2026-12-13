<script lang="ts">
	import type { Snippet } from 'svelte';
	import Plus from '@lucide/svelte/icons/plus';
	import Wallet from '@lucide/svelte/icons/wallet';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import type { Order } from '$api/Order';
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
	import { paymentsReady, type OrderPaymentsState } from './payments.svelte.js';

	let {
		order,
		payments,
		masters,
		canEdit,
		prepayment,
		total,
		children
	}: {
		order: Order;
		payments: OrderPaymentsState | null;
		masters: MasterList;
		canEdit: boolean;
		prepayment: boolean;
		total: number | null;
		children?: Snippet;
	} = $props();
	const t = ru.order.payments;
	const editable = $derived(canEdit && order.deleted_at === null);
	const paid = $derived(paymentsReady(payments) ? payments.paid : null);
	const balance = $derived(total !== null && paid !== null ? total - paid : null);
	let accepting = $state(false);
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
			<Button size="sm" icon={Plus} disabled={paid === null} onclick={() => (accepting = true)}
				>{prepayment ? t.addPrepayment : t.add}</Button
			>
		{/if}
	{/snippet}
	{@render children?.()}
	<div class="order-total num" role="status" aria-label={ru.order.orderTotal}>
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
			<span class="due">
				{balance !== null && balance < 0 ? t.overpaid : ru.order.toPay}
				<strong>{balance === null ? '—' : formatMoney(Math.abs(balance))}</strong>
			</span>
		</div>
		{#if payments && paid !== null && payments.prepayment > 0 && payments.prepayment < paid}
			<div class="muted">{t.includingPrepayment(formatMoney(payments.prepayment))}</div>
		{/if}
	</div>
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
						><time datetime={p.day}
							>{dateText(p.day)}{p.payment_time
								? ' ' + formatPaymentTime(p.payment_time)
								: ''}</time
						>
						· <strong>{formatMoney(p.amount)}</strong>{p.received_by ? ' · ' + p.received_by : ''} · {t
							.methods[p.payment_method ?? 'unknown']}</span
					>
					{#if editable}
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
{#if editable && payments}
	{@const current = payments}
	<PaymentDialog
		{prepayment}
		bind:open={accepting}
		{order}
		{masters}
		{balance}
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
