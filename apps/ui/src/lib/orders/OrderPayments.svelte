<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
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
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Section from '#lib/ui/Section.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { MasterList } from './masters.js';
	import PaymentDialog from './PaymentDialog.svelte';
	import type { OrderPaymentsState } from './payments.svelte.js';
	import { adjustmentAmount } from '#lib/format/money.js';
	import { remaining } from './view.js';

	let {
		order,
		payments,
		masters,
		canEdit
	}: { order: Order; payments: OrderPaymentsState; masters: MasterList; canEdit: boolean } =
		$props();
	const t = ru.order.payments;
	const editable = $derived(canEdit && order.deleted_at === null);
	const balance = $derived(
		remaining(
			{
				final_price: order.final_price,
				discount: adjustmentAmount(order.discount_rule, order.final_price),
				urgency_fee: adjustmentAmount(order.urgency_rule, order.final_price)
			},
			payments.paid
		)
	);
	let accepting = $state(false);
	let selected = $state<OrderPayment | null>(null);
	const dateText = (day: string) =>
		parseLocalDateTime(day)?.year === serverClock.now().year
			? formatDayMonth(day)
			: formatDate(day);

	async function remove() {
		if (!selected) return;
		try {
			await payments.remove(selected.id);
		} catch (e) {
			toast.show({ message: t.removeFailed(errorReason(e)), tone: 'danger' });
		}
	}
</script>

<Section title={t.title} help={ru.help.order.payments} region>
	{#snippet actions()}
		{#if editable}
			<Button
				size="sm"
				icon={Plus}
				disabled={!payments.loaded || payments.loading || !!payments.error || payments.adding}
				onclick={() => (accepting = true)}>{t.add}</Button
			>
		{/if}
	{/snippet}
	{#if payments.error}
		<p class="error" role="alert">{payments.error}</p>
		<div>
			<Button size="sm" busy={payments.loading} onclick={() => void payments.load()}
				>{ru.common.retry}</Button
			>
		</div>
	{:else if !payments.loaded}
		<p class="muted" aria-busy="true">{ru.common.loading}</p>
	{:else}
		{#if payments.payments.length}
			<ul>
				{#each payments.payments as p (p.id)}
					<li>
						<span class="num"
							><time datetime={p.day}
								>{dateText(p.day)}{p.payment_time
									? ' ' + formatPaymentTime(p.payment_time)
									: ''}</time
							>
							· {formatMoney(p.amount)}{p.received_by ? ' · ' + p.received_by : ''} · {t.methods[
								p.payment_method ?? 'unknown'
							]}</span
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
		{:else}
			<p class="muted">{t.empty}</p>
		{/if}
		<div class="totals num">
			<p>{t.paid} {formatMoney(payments.paid)}</p>
			<p>
				{balance === null
					? t.noTotal
					: `${balance < 0 ? t.overpaid : t.remaining} ${formatMoney(Math.abs(balance))}`}
			</p>
		</div>
	{/if}
</Section>
{#if editable}
	<PaymentDialog
		bind:open={accepting}
		{order}
		{masters}
		{balance}
		onaccept={(input) => payments.add(input)}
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
	li,
	.totals {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	li {
		overflow-wrap: anywhere;
	}
	.totals {
		flex-wrap: wrap;
		font-weight: 500;
	}
	.muted {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.error {
		color: var(--danger-text);
	}
</style>
