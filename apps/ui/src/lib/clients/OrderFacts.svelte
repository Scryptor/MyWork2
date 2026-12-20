<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { Order } from '$api/Order';
	import type { OrderListItem } from '$api/OrderListItem';
	import { app } from '#lib/app/context.svelte.js';
	import { formatFull, formatMoney } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import { isNoWarranty, orderTotal, settlementLabel } from '#lib/orders/view.js';

	let {
		o,
		issued,
		extended = false,
		repair = null,
		children
	}: {
		o: OrderListItem;
		issued: boolean;
		extended?: boolean;
		repair?: Pick<Order, 'warranty' | 'warranty_term'> | null;
		children?: Snippet;
	} = $props();
	const t = ru.client;
	const total = $derived(orderTotal(o));
	const label = $derived(settlementLabel(o));
</script>

<dl>
	{#if o.issued_at && o.settlement?.kind !== 'buyout'}
		<div>
			<dt>{issued ? ru.orders.issuedAt : t.issuedBefore}</dt>
			<dd>{formatFull(o.issued_at)}</dd>
		</div>
	{/if}
	{#if o.master.trim()}
		<div>
			<dt>{ru.order.master}</dt>
			<dd>{o.master}</dd>
		</div>
	{/if}
	{#if extended && o.service_point_id !== null}
		<div>
			<dt>{ru.order.point}</dt>
			<dd>
				{app.points.find((p) => p.id === o.service_point_id)?.name ??
					ru.order.pointNumber(o.service_point_id)}
			</dd>
		</div>
	{/if}
	{#if extended && o.serial.trim() && o.serial.trim() !== '-'}
		<div>
			<dt>{ru.order.serial}</dt>
			<dd>{o.serial}</dd>
		</div>
	{/if}
	{#if extended && repair && (repair.warranty.trim() || isNoWarranty(repair))}
		<div>
			<dt>{ru.order.warranty}</dt>
			<dd>{isNoWarranty(repair) ? ru.order.noWarranty : repair.warranty}</dd>
		</div>
	{/if}
	{#if o.urgency_fee > 0}
		<div>
			<dt>{ru.order.urgency}</dt>
			<dd>{formatMoney(o.urgency_fee)}</dd>
		</div>
	{/if}
	{#if o.discount > 0}
		<div>
			<dt>{ru.order.discount}</dt>
			<dd>{formatMoney(o.discount)}</dd>
		</div>
	{/if}
	{#if o.settlement?.waiver}
		<div>
			<dt>{ru.settlement.waiver}</dt>
			<dd>{formatMoney(o.settlement.waiver)}</dd>
		</div>
	{/if}
	{#if o.settlement?.kind === 'buyout'}
		<div>
			<dt>{ru.settlement.payout}</dt>
			<dd>{formatMoney(o.settlement.buyout)}</dd>
		</div>
	{/if}
	{#if o.prepayment > 0}
		<div>
			<dt>{ru.intake.prepayment}</dt>
			<dd>{formatMoney(o.prepayment)}</dd>
		</div>
	{/if}
	{#if o.paid > o.prepayment}
		<div>
			<dt>{ru.order.payments.paid}</dt>
			<dd>{formatMoney(o.paid)}</dd>
		</div>
	{/if}
</dl>
<div class="bottom" class:extended>
	{#if total === null}
		<span class="muted">{t.brief.noTotal}</span>
	{:else}
		<span class="total">
			<span class="muted">{ru.order.orderTotal}</span>
			<strong class="num">{formatMoney(total)}</strong>
		</span>
	{/if}
	{#if label}<span class="num">{label}</span>{/if}
	{@render children?.()}
</div>

<style>
	.bottom,
	.total,
	dl > div {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-1) var(--space-2);
	}

	dl {
		display: grid;
		gap: var(--space-1);
		margin: 0;
		font-size: var(--text-sm);
	}
	dl:empty {
		display: none;
	}
	dt {
		color: var(--text-3);
	}
	dd {
		margin: 0;
		color: var(--text);
		font-variant-numeric: tabular-nums;
	}
	.bottom {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
		gap: var(--space-2);
	}
	.total {
		flex: 1 1 auto;
	}
	.extended .total {
		flex-direction: column;
		align-items: start;
		gap: 0;
	}
	.total strong {
		color: var(--accent-text);
		font-size: var(--text-lg);
		font-weight: 600;
	}
	.muted {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
