<!-- The right column of the intake (spec 6.5): what is left to fill, the client's past orders and the
     orders with the same IMEI, with the warranty check. -->
<script lang="ts">
	import ClipboardList from '@lucide/svelte/icons/clipboard-list';
	import History from '@lucide/svelte/icons/history';
	import type { OrderListItem } from '$api/OrderListItem';
	import type { SerialKind } from '$api/SerialKind';
	import { errorMessage } from '#lib/api/client.js';
	import { deviceWindow } from '#lib/devices/history.svelte.js';
	import DeviceList from '#lib/devices/DeviceList.svelte';
	import type { DeviceSummary } from '$api/DeviceSummary';
	import { listOrders } from '#lib/api/orders.js';
	import { app } from '#lib/app/context.svelte.js';
	import { createPagedList, type Paged } from '#lib/app/paged-list.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import { deviceOf } from '#lib/orders/view.js';
	import OrderPreview from '#lib/clients/OrderPreview.svelte';
	import { phoneLine } from '#lib/clients/brief.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import HoverCard from '#lib/ui/HoverCard.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Section from '#lib/ui/Section.svelte';
	import StatusBadge from '#lib/ui/StatusBadge.svelte';
	import { REQUIRED_LABELS, serialQuery, type RequiredKey } from './draft.js';

	let {
		missing,
		wrong,
		phoneError,
		clientId,
		serial,
		serialKind,
		locked,
		onopen,
		onreuse,
		onpick,
		needsSource,
		needsConfirmation,
		selected
	}: {
		missing: RequiredKey[];
		/** Labels of the money fields holding text that is not an amount. */
		wrong: string[];
		phoneError?: string;
		clientId: number | null;
		serial: string;
		serialKind?: SerialKind | null;
		locked: boolean;
		/** An order of the column was clicked. */
		onopen: (id: number) => void;
		onreuse: (order: OrderListItem) => void;
		onpick: (device: DeviceSummary) => void;
		selected?: string;
		needsSource: boolean;
		needsConfirmation: boolean;
	} = $props();

	const t = ru.intake;
	const SHOWN = 5;

	// У каждого клиента свой список: поздний ответ не добавит строки к истории другого клиента.
	const pastOrders = $derived.by(() => {
		const id = clientId;
		if (id === null) return null;
		return createPagedList<OrderListItem, Paged>(({ offset }, signal) =>
			listOrders({ client_id: id, limit: SHOWN, offset }, signal)
		);
	});
	$effect(() => {
		const history = pastOrders;
		if (!history) return;
		history.load({});
		return () => history.dispose();
	});

	const query = $derived(serialQuery(serial));
	function preview(d: DeviceSummary) {
		deviceWindow.open({ id: d.anchor_id, clientId: clientId ?? 0, onpick, onopen });
	}
</script>

<aside class="aside" aria-label={t.summary}>
	<Card padding="sm">
		<Section title={t.summary} icon={ClipboardList}>
			{#if missing.length > 0}
				<p class="missing">{t.missing(missing.map((k) => REQUIRED_LABELS[k]).join(', '))}</p>
			{/if}
			{#if phoneError}<p class="missing">{phoneError}</p>{/if}
			{#if wrong.length > 0}
				<p class="missing">{t.wrongSum(wrong.join(', '))}</p>
			{/if}
			{#if needsSource}<p class="missing">Укажите исходный ремонт</p>{/if}
			{#if needsConfirmation}<p class="missing">Проверьте открытый заказ</p>{/if}
			{#if missing.length === 0 && wrong.length === 0 && !phoneError && !needsSource && !needsConfirmation}
				<p class="ready">{t.ready}</p>
			{/if}
		</Section>
	</Card>

	{#if query}
		<DeviceList
			title={serialKind === 'sn' ? t.seenSn : t.seenSerial}
			{query}
			serialOnly
			{locked}
			exclude={selected}
			onopen={preview}
			{onpick}
		/>
	{/if}
	{#if clientId !== null}
		<DeviceList
			title={ru.devices.clientDevices}
			{clientId}
			onopenorder={onopen}
			{locked}
			exclude={selected}
			onopen={preview}
			{onpick}
		/>
	{/if}

	{#if pastOrders && (pastOrders.rows.length || pastOrders.loading || pastOrders.error)}
		{@const history = pastOrders}
		<Card padding="sm">
			<Section title={t.pastOrders} icon={History}>
				{#if history.rows.length}
					<ul class="orders" aria-label={t.pastOrders}>
						{#each history.rows as o (o.id)}
							{@const status = app.statusById(o.status_id)}
							<li>
								{#snippet entry(props: Record<string, unknown>)}
									<button {...props} type="button" class="order" onclick={() => onopen(o.id)}>
										<span class="num">№ {o.id} · {formatDate(o.received_at)}</span>
										<span>{deviceOf(o)}</span>
										{#if display.phone}<span class="muted">{phoneLine(o, status?.kind)}</span>{/if}
									</button>
								{/snippet}
								{#if display.phone}
									{@render entry({})}
								{:else}
									<HoverCard side="left">
										{#snippet trigger(props)}{@render entry(props)}{/snippet}
										<OrderPreview {o} {status} />
									</HoverCard>
								{/if}
								{#if status}<StatusBadge name={status.name} color={status.color} size="sm" />{/if}
								<Button size="sm" disabled={locked} onclick={() => onreuse(o)}
									>{t.reuseDevice}</Button
								>
							</li>
						{/each}
					</ul>
				{:else if history.loading}
					<p class="muted" role="status">{ru.common.loading}</p>
				{/if}
				{#if history.total > history.rows.length}
					<p class="muted">{t.pastTotal(countLabel(history.total, ru.orders.forms))}</p>
				{/if}
				{#if history.error}
					<p class="missing" role="alert">{errorMessage(history.error)}</p>
				{/if}
				{#if history.error || history.total > history.rows.length}
					<div>
						<Button
							size="sm"
							disabled={history.loading}
							busy={history.loading}
							onclick={() => (history.rows.length ? history.loadMore() : history.load({}))}
							>{history.error ? ru.common.retry : t.morePastOrders}</Button
						>
					</div>
				{/if}
			</Section>
		</Card>
	{/if}
</aside>

<style>
	.aside {
		position: sticky;
		top: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.aside p {
		margin: 0;
	}
	.missing {
		color: var(--warning-text);
	}
	.ready {
		color: var(--success-text);
	}
	.muted {
		color: var(--text-3);
	}
	.orders {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.orders li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
		font-size: var(--text-sm);
	}
	.order {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-2);
		padding: 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: start;
		text-decoration: underline;
		text-underline-offset: 2px;
		cursor: pointer;
	}
	:global(:is([data-width='xs'], [data-width='sm'])) .aside {
		position: static;
	}
</style>
