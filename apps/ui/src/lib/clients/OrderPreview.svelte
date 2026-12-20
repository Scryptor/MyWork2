<script lang="ts">
	import type { OrderListItem } from '$api/OrderListItem';
	import type { Status } from '$api/Status';
	import { formatDate } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { deviceOf } from '#lib/orders/view.js';
	import StatusBadge from '#lib/ui/StatusBadge.svelte';
	import OrderFacts from './OrderFacts.svelte';

	let { o, status }: { o: OrderListItem; status: Status | undefined } = $props();
	const t = ru.client;
</script>

<div class="preview" role="group" aria-label={t.orderPreview(o.id)}>
	<div class="headline">
		<span class="number num">№ {o.id}</span>
		<span class="muted num">{formatDate(o.received_at)}</span>
		{#if status}<StatusBadge name={status.name} color={status.color} size="sm" />{/if}
	</div>
	<strong class="model">{deviceOf(o)}</strong>
	{#if o.malfunction.trim()}
		<div class="description">
			<span class="muted">{ru.order.malfunction}</span>
			<span class="fault">{o.malfunction.trim()}</span>
		</div>
	{/if}
	<OrderFacts {o} issued={status?.kind === 'issued'} />
</div>

<style>
	.preview {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		overflow-wrap: anywhere;
		width: 17rem;
		max-width: 100%;
	}

	.number {
		color: var(--accent-text);
		font-weight: 600;
	}

	.muted {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}

	.headline :global(.badge) {
		margin-inline-start: auto;
		min-width: 0;
		height: auto;
		min-height: var(--space-5);
		white-space: normal;
	}

	.headline :global(.dot) {
		flex: none;
	}

	.headline {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		justify-content: flex-start;
		gap: var(--space-1) var(--space-2);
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
</style>
