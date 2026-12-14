<!-- Заказы клиента. Короткая сводка при наведении, подробности ремонта по нажатию. -->
<script lang="ts">
	import { resolve } from '$app/paths';
	import ArrowUpRight from '@lucide/svelte/icons/arrow-up-right';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import ClipboardList from '@lucide/svelte/icons/clipboard-list';
	import { tick } from 'svelte';
	import type { Order } from '$api/Order';
	import type { OrderListItem } from '$api/OrderListItem';
	import { errorMessage } from '#lib/api/client.js';
	import { getOrder, listOrders } from '#lib/api/orders.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import {
		formatDate,
		formatFull,
		formatMoney,
		formatRelative,
		groupDigits
	} from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import { onOrderChanged, onOrderPaid } from '#lib/orders/events.js';
	import { withOrder, withPaid } from '#lib/orders/list.svelte.js';
	import { deviceOf, isNoWarranty, orderTotal, settlementLabel } from '#lib/orders/view.js';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import HoverCard from '#lib/ui/HoverCard.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import StatusBadge from '#lib/ui/StatusBadge.svelte';
	import { phoneLine } from './brief.js';

	const LIMIT = 50;
	const PREVIEW = 3;
	const listId = $props.id();

	let { clientId, onopen }: { clientId: number; onopen: (id: number) => void } = $props();

	const t = ru.client;
	let orders = $state.raw<OrderListItem[] | null>(null);
	let total = $state(0);
	let expanded = $state(false);
	const visible = $derived(orders && !expanded ? orders.slice(0, PREVIEW) : orders);
	let failure = $state<string | null>(null);
	let token = 0;

	// Список уже содержит сведения об устройстве и платежах. Работы и гарантия
	// нужны только для раскрытого заказа. Остальные поля карточки не храним.
	let openId = $state<number | null>(null);
	let repair = $state.raw<Pick<Order, 'work_done' | 'warranty' | 'warranty_term'> | null>(null);
	let repairFailed = $state(false);
	let pending: AbortController | null = null;
	const detailId = (id: number) => `${listId}-details-${id}`;

	function collapse() {
		pending?.abort();
		pending = null;
		openId = null;
		repair = null;
		repairFailed = false;
	}

	function syncOrder(o: Order) {
		update(o.id, (row) => {
			if (o.version < row.version) return;
			if (openId === o.id) {
				repair = { work_done: o.work_done, warranty: o.warranty, warranty_term: o.warranty_term };
				repairFailed = false;
			}
			return withOrder(row, o, app.statusById(o.status_id)?.kind);
		});
	}

	async function reveal(id: number) {
		await tick();
		if (openId !== id) return;
		document.getElementById(detailId(id))?.parentElement?.scrollIntoView?.({ block: 'nearest' });
	}

	async function expand(id: number) {
		collapse();
		openId = id;
		const request = new AbortController();
		pending = request;
		void reveal(id);
		// При ошибке сведения из списка и переход к заказу остаются доступны.
		const o = await getOrder(id, request.signal).catch(() => null);
		if (request.signal.aborted) return;
		pending = null;
		if (o && o.client_id === clientId && !o.deleted_at) syncOrder(o);
		repairFailed = !repair;
		void reveal(id);
	}

	function toggleList() {
		expanded = !expanded;
		if (openId !== null && !visible?.some((o) => o.id === openId)) collapse();
	}

	async function load(id: number) {
		const mine = ++token;
		failure = null;
		try {
			const page = await listOrders({
				client_id: id,
				sort: 'received_at',
				descending: true,
				limit: LIMIT
			});
			if (mine !== token) return;
			orders = page.items;
			total = page.total;
			if (openId !== null && !visible?.some((o) => o.id === openId)) collapse();
		} catch (e) {
			if (mine !== token) return;
			failure = errorMessage(e);
		}
	}

	$effect(() => {
		orders = null;
		expanded = false;
		void load(clientId);
		return collapse;
	});

	function update(id: number, change: (row: OrderListItem) => OrderListItem | undefined) {
		if (!orders) return;
		const at = orders.findIndex((row) => row.id === id);
		const row = orders[at];
		const next = row && change(row);
		if (next) orders = orders.with(at, next);
	}

	$effect(() => onOrderPaid((id, sums) => update(id, (row) => withPaid(row, sums))));
	// An order of this client accepted («Новый заказ») comes in; one changed (its status in the order
	// panel, its money) is updated in place, the brief too.
	$effect(() =>
		onOrderChanged((o, change) => {
			if (o.client_id !== clientId) return;
			if (change === 'created' || change === 'deleted') return void load(clientId);
			syncOrder(o);
		})
	);
</script>

{#snippet row(o: OrderListItem)}
	{@const s = app.statusById(o.status_id)}
	{@const active = openId === o.id}
	{@const second = phoneLine(o, s?.kind)}
	{#snippet trigger(props: Record<string, unknown>)}
		<button
			{...props}
			aria-haspopup={undefined}
			type="button"
			class="order"
			aria-expanded={active}
			aria-controls={detailId(o.id)}
			onclick={() => (active ? collapse() : expand(o.id))}
		>
			<span class="summary">
				<span class="number num">№ {o.id}</span>
				<span class="device">{deviceOf(o)}</span>
				<span class="arrow"><ChevronDown size={16} aria-hidden="true" /></span>
			</span>
			<span class="details">
				<span class="muted num">
					{active ? formatFull(o.received_at) : formatRelative(o.received_at, serverClock.now())}
				</span>
				{#if s}<StatusBadge name={s.name} color={s.color} size="sm" />{/if}
			</span>
			{#if !active && second}<span class="second num">{second}</span>{/if}
		</button>
	{/snippet}
	<li class:active>
		{#if display.phone}
			{@render trigger({})}
		{:else}
			<HoverCard side="left" disabled={active} {trigger}>
				<div class="preview" role="group" aria-label={t.orderPreview(o.id)}>
					<div class="headline">
						<span class="number num">№ {o.id}</span>
						<span class="muted num">{formatDate(o.received_at)}</span>
						{#if s}<StatusBadge name={s.name} color={s.color} size="sm" />{/if}
					</div>
					<strong class="model">{deviceOf(o)}</strong>
					{#if o.malfunction.trim()}
						<div class="description">
							<span class="muted">{ru.order.malfunction}</span>
							<span class="fault">{o.malfunction.trim()}</span>
						</div>
					{/if}
					{@render facts(o, s?.kind === 'issued', false)}
					<div class="bottom">{@render totalLine(o)}</div>
				</div>
			</HoverCard>
		{/if}
		<div id={detailId(o.id)} hidden={!active}>
			{#if active}
				{@render details(o, s?.kind === 'issued')}
			{/if}
		</div>
	</li>
{/snippet}

{#snippet details(o: OrderListItem, issued: boolean)}
	<div class="brief">
		{#if o.malfunction.trim()}
			<div class="description">
				<span class="muted">{ru.order.malfunction}</span>
				<span>{o.malfunction}</span>
			</div>
		{/if}
		{#if repair?.work_done.trim()}
			<div class="description">
				<span class="muted">{ru.order.workDone}</span>
				<span>{repair.work_done}</span>
			</div>
		{:else if repairFailed}
			<div class="retry">
				<span role="status">{t.repairFailed}</span>
				<Button size="sm" onclick={() => expand(o.id)}>{ru.common.retry}</Button>
			</div>
		{:else if !repair}
			<Skeleton height="1rem" width="70%" />
		{/if}
		{@render facts(o, issued, true)}
		<div class="bottom">
			{@render totalLine(o)}
			<Button size="sm" iconEnd={ArrowUpRight} onclick={() => onopen(o.id)}
				>{ru.shortcuts.openOrder}</Button
			>
		</div>
	</div>
{/snippet}

{#snippet facts(o: OrderListItem, issued: boolean, extended: boolean)}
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
{/snippet}

{#snippet totalLine(o: OrderListItem)}
	{@const total = orderTotal(o)}
	{@const label = settlementLabel(o)}
	{#if total === null}
		<span class="muted">{t.brief.noTotal}</span>
	{:else}
		<span class="total">
			<span class="muted">{ru.order.orderTotal}</span>
			<strong class="num">{formatMoney(total)}</strong>
		</span>
	{/if}
	{#if label}<span class="num">{label}</span>{/if}
{/snippet}

<Card padding="sm">
	<Section title={t.orders} icon={ClipboardList} region>
		{#snippet actions()}
			{#if orders && !failure}
				<span class="muted num">{groupDigits(String(total))}</span>
			{/if}
		{/snippet}
		{#if failure}
			<p class="muted">{t.ordersFailed}: {failure}</p>
			<div>
				<Button size="sm" onclick={() => void load(clientId)}>{ru.common.retry}</Button>
			</div>
		{:else if !orders || !visible}
			<div class="loading" aria-busy="true">
				<Skeleton height="2.5rem" />
				<Skeleton height="2.5rem" />
			</div>
		{:else if orders.length === 0}
			<p class="muted">{t.noOrders}</p>
		{:else}
			<ul id={listId} class="orders" aria-label={t.orders}>
				{#each visible as o (o.id)}
					{@render row(o)}
				{/each}
			</ul>
			{#if orders.length > PREVIEW}
				<div class="toggle">
					<Button
						size="sm"
						variant="ghost"
						icon={expanded ? ChevronUp : ChevronDown}
						aria-expanded={expanded}
						aria-controls={listId}
						onclick={toggleList}
					>
						{expanded ? t.foldOrders : t.showOrders(orders.length - PREVIEW)}
					</Button>
				</div>
			{/if}
			{#if total > orders.length}
				<p class="muted">
					{t.moreOrders(visible.length, total)} ·
					<a href={resolve(`orders?client=${clientId}&chips=all`)}>{t.allOrders}</a>
				</p>
			{/if}
		{/if}
	</Section>
</Card>

<style>
	.orders {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li:not(.active) + li:not(.active) {
		border-top: 1px solid var(--border);
	}
	.order {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		width: 100%;
		padding: var(--space-2);
		border: 0;
		border-radius: var(--radius-md);
		background: transparent;
		color: var(--text);
		font: inherit;
		font-size: var(--text-md);
		text-align: left;
		overflow-wrap: anywhere;
		cursor: pointer;
	}
	@media (hover: hover) {
		.order:hover {
			background: var(--surface-3);
		}
	}
	.summary,
	.details {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-2);
	}
	.summary {
		font-weight: 500;
	}
	.number {
		color: var(--accent-text);
		font-weight: 600;
	}
	.device {
		flex: 1;
		min-width: 0;
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
	}
	.details {
		justify-content: space-between;
	}
	.headline :global(.badge),
	.details :global(.badge) {
		min-width: 0;
		height: auto;
		min-height: var(--space-5);
		white-space: normal;
	}
	.headline :global(.dot),
	.details :global(.dot) {
		flex: none;
	}
	.second {
		display: none;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	@media (hover: none) {
		.second {
			display: block;
		}
	}
	:global([data-width='xs']) .second {
		display: block;
	}
	.toggle {
		display: flex;
		justify-content: center;
	}
	.arrow {
		display: inline-flex;
		flex: none;
		color: var(--text-3);
		transition: transform var(--duration-fast);
	}
	.active .arrow {
		transform: rotate(180deg);
		color: var(--accent-text);
	}
	.active .device {
		display: block;
	}
	.active {
		background: var(--surface-2);
		border-radius: var(--radius-md);
		scroll-margin-block: var(--space-2);
	}
	.brief,
	.preview {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.brief {
		padding: 0 var(--space-2) var(--space-2);
	}
	.preview {
		width: 17rem;
		max-width: 100%;
	}
	.preview .headline,
	.bottom,
	.retry,
	.total,
	dl > div {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-1) var(--space-2);
	}
	.preview .headline {
		justify-content: flex-start;
	}
	.preview .headline :global(.badge) {
		margin-inline-start: auto;
	}
	.model {
		font-size: var(--text-lg);
		font-weight: 600;
	}
	.description {
		display: grid;
		gap: var(--space-0-5);
		white-space: pre-line;
	}
	.model,
	.fault {
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 3;
		line-clamp: 3;
		overflow: hidden;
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
	.retry {
		color: var(--danger-text);
		font-size: var(--text-sm);
	}
	.bottom {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
		gap: var(--space-2);
	}
	.total {
		flex: 1 1 auto;
	}
	.brief .total {
		flex-direction: column;
		align-items: start;
		gap: 0;
	}
	.total strong {
		color: var(--accent-text);
		font-size: var(--text-lg);
		font-weight: 600;
	}
	a {
		color: var(--accent);
	}
	.muted {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.loading {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
</style>
