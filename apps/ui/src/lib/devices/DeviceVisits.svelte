<script lang="ts">
	import type { DeviceVisit } from '$api/DeviceVisit';
	import { formatDate } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Badge from '#lib/ui/Badge.svelte';
	let {
		visits,
		current,
		onopen
	}: { visits: DeviceVisit[]; current?: number; onopen?: (id: number) => void } = $props();
	const t = ru.devices;
	const ownOrders = $derived(new Set(visits.filter((v) => !v.other_client).map((v) => v.order_id)));
</script>

<ol class:phone={display.phone}>
	{#each visits as v (v.order_id)}
		{@const details = v.other_client ? null : v.details}
		<li class:current={current === v.order_id}>
			<div class="top">
				{#if onopen && !v.other_client && current !== v.order_id}
					<button type="button" onclick={() => onopen?.(v.order_id)}>№ {v.order_id}</button>
				{:else}
					<strong class="num">№ {v.order_id}</strong>
				{/if}
				<span class="num"
					>{formatDate(v.received_at)}{v.issued_at ? ' – ' + formatDate(v.issued_at) : ''}</span
				>
				<Badge tone={v.issued_at ? 'neutral' : 'info'}>{v.status}</Badge>
				{#if details?.price != null}<strong class="price num">{formatMoney(details.price)}</strong
					>{/if}
			</div>
			{#if v.related_order_id}
				<div class="tag">
					{v.warranty_state ? t[v.warranty_state] : t.repeated}
					{#if ownOrders.has(v.related_order_id)}
						· {t.source(v.related_order_id)}{/if}
				</div>
			{/if}
			{#if details}
				{#if details.malfunction}<p>{details.malfunction}</p>{/if}
				{#if details.work_done}<p class="muted">{details.work_done}</p>{/if}
				{#if details.conclusion}<p>{details.conclusion}</p>{/if}
			{:else if v.other_client}
				<p class="muted">Другой клиент · подробности скрыты</p>
			{/if}
			{#if v.warranty_until}<span class="muted"
					>{t.warrantyUntil(formatDate(v.warranty_until))}</span
				>
			{:else if details?.warranty && v.can_reference}<span class="muted">{details.warranty}</span
				>{/if}
		</li>
	{/each}
</ol>

<style>
	ol {
		padding: 0;
		margin: 0;
		list-style: none;
		display: grid;
		gap: var(--space-2);
		min-width: 0;
	}
	li {
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		padding: var(--space-3);
		min-width: 0;
		display: grid;
		gap: var(--space-1);
		overflow-wrap: anywhere;
	}
	li.current {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.top {
		display: flex;
		gap: var(--space-2);
		align-items: center;
		flex-wrap: wrap;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	button,
	strong {
		font-size: var(--text-md);
		font-weight: 600;
		color: var(--text);
	}
	button {
		padding: 0;
		background: none;
		color: var(--accent-text);
		border: 0;
		cursor: pointer;
		text-decoration: underline;
	}
	.price {
		margin-left: auto;
	}
	.phone .price {
		margin-left: 0;
	}
	p {
		margin: 0;
		white-space: pre-wrap;
	}
	.muted {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.tag {
		font-weight: 600;
		color: var(--accent-text);
	}
</style>
