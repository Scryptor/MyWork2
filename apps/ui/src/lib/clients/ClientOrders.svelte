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
	import { formatFull, formatRelative, groupDigits } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import { onOrderChanged, onOrderPaid } from '#lib/orders/events.js';
	import { withOrder, withPaid } from '#lib/orders/list.svelte.js';
	import { deviceOf } from '#lib/orders/view.js';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import HoverCard from '#lib/ui/HoverCard.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import StatusBadge from '#lib/ui/StatusBadge.svelte';
	import { phoneLine } from './brief.js';
	import OrderFacts from './OrderFacts.svelte';
	import OrderPreview from './OrderPreview.svelte';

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
				<OrderPreview {o} status={s} />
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
		<OrderFacts {o} {issued} extended {repair}>
			<Button size="sm" iconEnd={ArrowUpRight} onclick={() => onopen(o.id)}
				>{ru.shortcuts.openOrder}</Button
			>
		</OrderFacts>
	</div>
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
	.details :global(.badge) {
		min-width: 0;
		height: auto;
		min-height: var(--space-5);
		white-space: normal;
	}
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
	.brief {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		overflow-wrap: anywhere;
		padding: 0 var(--space-2) var(--space-2);
	}

	.description {
		display: grid;
		gap: var(--space-0-5);
		white-space: pre-line;
	}

	.retry {
		display: flex;
		color: var(--danger-text);
		font-size: var(--text-sm);
		align-items: center;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-1) var(--space-2);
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
