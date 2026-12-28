<script lang="ts">
	import type { DeviceSummary } from '$api/DeviceSummary';
	import type { DeviceListQuery } from '$api/DeviceListQuery';
	import { formatDate } from '#lib/format/date.js';
	import { deviceOf } from '#lib/orders/view.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Section from '#lib/ui/Section.svelte';
	import History from '@lucide/svelte/icons/history';
	import { devicePages, deviceSerial } from './history.svelte.js';
	import ClientDevicesDialog from './ClientDevicesDialog.svelte';

	let {
		title,
		clientId,
		query = '',
		serialOnly = false,
		exclude,
		locked = false,
		onopen,
		onopenorder,
		onpick,
		showEmpty = false
	}: {
		title: string;
		clientId?: number;
		query?: string;
		serialOnly?: boolean;
		exclude?: string;
		locked?: boolean;
		onopen: (device: DeviceSummary) => void;
		/** Из карточки или приёмки можно открыть полный список этого клиента. */
		onopenorder?: (id: number) => void;
		onpick?: (device: DeviceSummary) => void;
		showEmpty?: boolean;
	} = $props();
	const t = ru.devices;
	const params = $derived<DeviceListQuery>({
		client_id: clientId,
		q: query.trim() || undefined,
		serial_only: serialOnly
	});
	const scope = $derived(`${clientId}:${serialOnly}`);
	const results = $derived.by(() => {
		// Внутри одного поиска оставляем карточки до ответа. Чужие устройства скрываем сразу.
		void scope;
		return devicePages(5);
	});
	$effect(() => {
		const current = results;
		return () => current.dispose();
	});
	let requested = $state.raw<DeviceListQuery>();
	$effect(() => {
		const current = results;
		const request = params;
		const timer = setTimeout(
			() => {
				requested = request;
				current.load(request);
			},
			query ? 250 : 0
		);
		return () => clearTimeout(timer);
	});
	const waiting = $derived(requested !== params);
	const blocked = $derived(locked || waiting || results.loading);
	let browsing = $state<number | null>(null);
	$effect(() => {
		if (browsing && browsing !== clientId) browsing = null;
	});
	const error = $derived(waiting ? null : results.error);
	const more = $derived(!waiting && results.total > results.rows.length);
	const cards = $derived(results.rows.filter((row) => row.device.id !== exclude));
</script>

{#if cards.length || error || showEmpty || more || (onopenorder && clientId)}
	<div class="devices" class:matching={serialOnly}>
		<Section {title} icon={History}>
			{#snippet actions()}
				{#if onopenorder && clientId}
					<Button size="sm" disabled={locked} onclick={() => (browsing = clientId ?? null)}>
						{t.all}{results.total ? ` (${results.total})` : ''}
					</Button>
				{/if}
			{/snippet}
			{#if cards.length}
				<ul aria-label={title}>
					{#each cards as { device: d } (d.id)}
						<li>
							<button class="entry" type="button" disabled={blocked} onclick={() => onopen(d)}>
								<strong>{deviceOf(d) || ru.intake.device}</strong>
								{#if d.color || d.serial}<span
										>{[d.color, deviceSerial(d)].filter(Boolean).join(' · ')}</span
									>{/if}
								<span class="num"
									>№ {d.anchor_id} · {formatDate(d.received_at)} · {t.visits(d.visit_count)}</span
								>
								{#if query && d.previous_serials.length}<span>{t.prior(d.previous_serials)}</span
									>{/if}
							</button>
							{#if d.open_order_id}
								<span class="open"
									>{!clientId || d.open_order_id === d.anchor_id
										? t.open(d.open_order_id)
										: t.hasOpenOrder}</span
								>
							{/if}
							{#each d.active_warranties as term (term.order_id)}
								<span class="active">
									{#if !clientId || term.order_id === d.anchor_id}№ {term.order_id} ·
									{/if}
									{ru.intake.warrantyUntil(formatDate(term.until))}
								</span>
							{/each}
							{#if onpick}
								<div>
									<Button size="sm" disabled={blocked} onclick={() => onpick?.(d)}>{t.pick}</Button>
								</div>
							{/if}
						</li>
					{/each}
				</ul>
			{:else if waiting || results.loading}<span role="status">{ru.common.loading}</span>
			{:else if showEmpty && !error}<span>Других устройств не найдено</span>{/if}
			{#if error}<span role="alert">{error}</span>{/if}
			{#if error || more}
				<Button
					size="sm"
					busy={results.loading}
					onclick={() => (results.rows.length ? results.loadMore() : results.load(params))}
				>
					{error ? ru.common.retry : t.more}
				</Button>
			{/if}
		</Section>
	</div>
{/if}

{#if browsing && browsing === clientId && onopenorder}
	<ClientDevicesDialog
		{clientId}
		{locked}
		{onpick}
		onopen={onopenorder}
		onclose={() => (browsing = null)}
	/>
{/if}

<style>
	.devices {
		padding: var(--space-3);
		border: 1px solid var(--border);
		background: var(--surface);
		border-radius: var(--radius-md);
		min-width: 0;
	}
	.matching {
		border-inline-start: var(--space-1) solid var(--warning-text);
		background: var(--warning-soft);
	}
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
	}
	li,
	.entry {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-1);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	li + li {
		margin-top: var(--space-3);
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
	}
	.entry {
		width: 100%;
		text-align: left;
		color: var(--text-2);
		background: none;
		padding: 0;
		border: 0;
		cursor: pointer;
		font-size: var(--text-sm);
	}
	.entry strong {
		color: var(--accent-text);
		font-size: var(--text-md);
	}
	.entry:hover strong {
		text-decoration: underline;
	}
	.entry:disabled {
		cursor: default;
		opacity: 0.6;
	}
	.open,
	.active {
		font-size: var(--text-sm);
		font-weight: 500;
	}
	.open {
		color: var(--warning-text);
	}
	.active {
		color: var(--success-text);
	}
</style>
