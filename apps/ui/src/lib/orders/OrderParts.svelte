<!-- «Запчасти» of an order (decisions 4–6): what was written off from the stock, with the sum. Whoever sees
     the order sees the list; writing off and giving back need «Изменение заказов» and «Просмотр склада». A
     deleted order only shows it. The panel and the full card both use this block. -->
<script lang="ts">
	import Package from '@lucide/svelte/icons/package';
	import Plus from '@lucide/svelte/icons/plus';
	import Undo2 from '@lucide/svelte/icons/undo-2';
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import type { OrderPart } from '$api/OrderPart';
	import { errorReason } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { formatRelative } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { pointName } from '#lib/stock/places.js';
	import { stockItemHref } from '#lib/stock/view.js';
	import StockPickDialog from '#lib/stock/StockPickDialog.svelte';
	import Button from '#lib/ui/Button.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Section from '#lib/ui/Section.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { OrderPartsState } from './parts.svelte.js';

	let {
		parts,
		pointId = null,
		brand = '',
		model = '',
		panel = false,
		orderDeleted = false,
		onreviewed
	}: {
		parts: OrderPartsState;
		pointId?: number | null;
		brand?: string;
		model?: string;
		panel?: boolean;
		orderDeleted?: boolean;
		onreviewed?: () => void;
	} = $props();

	let prompt = $state<HTMLElement | null>(null);
	onMount(() => {
		if (!onreviewed) return;
		void parts.load();
		prompt?.scrollIntoView?.({ block: 'nearest' });
	});

	const t = ru.orderParts;
	const canView = $derived(app.can('stock_view'));
	const canWrite = $derived(app.can('orders_edit') && canView && !orderDeleted);
	const count = $derived(parts.parts.length);
	let expanded = $derived(!!parts.error || count > 0);
	const summary = $derived(
		parts.error
			? t.loadFailed
			: count
				? formatMoney(parts.total)
				: parts.loading
					? ru.common.loading
					: t.empty
	);

	let picking = $state(false);
	let giving = $state<OrderPart | null>(null);

	/** The line of a row: «имя × n — сумма». */
	const meta = (p: OrderPart) =>
		p.legacy ? t.legacy : t.by(p.added_by_name, formatRelative(p.added_at, serverClock.now()));

	function returnText(p: OrderPart) {
		if (!p.item_exists) return t.giveBackNoItem(p.name, p.quantity);
		if (p.service_point_id == null) return t.giveBackText(p.name, p.quantity);
		return `Вернуть «${p.name}» × ${p.quantity} на точку «${pointName(app.points, p.service_point_id)}» без ячейки?`;
	}

	async function giveBack(p: OrderPart) {
		try {
			await parts.giveBack(p.id);
		} catch (e) {
			toast.show({ message: t.giveBackFailed(errorReason(e)), tone: 'danger' });
		}
	}
</script>

{#snippet addButton()}
	{#if canWrite}
		<Button size="sm" icon={Plus} onclick={() => (picking = true)}>{t.add}</Button>
	{/if}
{/snippet}

{#snippet list()}
	{#if parts.error}
		<p class="error" role="alert">{t.loadFailed}: {parts.error}</p>
		<div>
			<Button size="sm" busy={parts.loading} onclick={() => void parts.load()}
				>{ru.common.retry}</Button
			>
		</div>
	{:else if parts.parts.length > 0}
		<ul>
			{#each parts.parts as p (p.id)}
				<li>
					<div class="line">
						<span class="text">
							{#if canView && p.item_exists && p.stock_item_id !== null}
								<a href={resolve(stockItemHref(p.stock_item_id))}>{p.name}</a>
							{:else}
								{p.name}
							{/if}
							× {p.quantity} — <span class="num">{formatMoney(p.sum)}</span>
						</span>
						{#if canWrite}
							<Button
								size="sm"
								variant="ghost"
								icon={Undo2}
								aria-label="{t.giveBack}: {p.name}"
								busy={parts.isReturning(p.id)}
								onclick={() => (giving = p)}>{t.giveBack}</Button
							>
						{/if}
					</div>
					<p class="meta">
						{meta(p)}{#if !p.item_exists}<span class="num"> · {t.noItem}</span>{/if}
					</p>
					{#if canView && (p.service_point_id != null || p.places.length > 0)}
						<p class="meta">
							{#if p.service_point_id != null}{pointName(app.points, p.service_point_id)}{/if}
							{#if p.service_point_id != null && p.places.length > 0}
								·
							{/if}
							{p.places.join(', ')}
						</p>
					{/if}
				</li>
			{/each}
		</ul>
		<p class="total num">{t.total} <strong>{formatMoney(parts.total)}</strong></p>
	{:else if !parts.loading && !panel}
		<p class="meta">{t.empty}</p>
	{/if}
{/snippet}

{#if panel}
	<Disclosure title={t.title} icon={Package} meta={summary} bind:expanded>
		{#if canWrite}<div>{@render addButton()}</div>{/if}
		{@render list()}
	</Disclosure>
{:else}
	<div class:review={!!onreviewed} bind:this={prompt}>
		<Section title={onreviewed ? t.check : t.title} icon={Package} region actions={addButton}>
			{@render list()}
			{#if onreviewed}
				<div><Button size="sm" variant="ghost" onclick={onreviewed}>{ru.common.close}</Button></div>
			{/if}
		</Section>
	</div>
{/if}

{#if canWrite}
	<StockPickDialog bind:open={picking} {parts} {pointId} {brand} {model} />
{/if}
<ConfirmDialog
	bind:open={() => giving !== null, (v) => !v && (giving = null)}
	title={t.giveBackTitle}
	description={giving === null ? '' : returnText(giving)}
	confirmLabel={t.giveBackConfirm}
	tone="primary"
	onconfirm={() => (giving ? giveBack(giving) : undefined)}
/>

<style>
	.review {
		padding: var(--space-3);
		border-radius: var(--radius-md);
		background: var(--accent-soft);
	}

	ul {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		overflow-wrap: anywhere;
	}
	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.text {
		min-width: 0;
	}
	p {
		margin: 0;
	}
	.meta {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.total {
		text-align: end;
	}
	.error {
		color: var(--danger-text);
	}
</style>
