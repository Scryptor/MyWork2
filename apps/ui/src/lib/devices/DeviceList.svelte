<script lang="ts">
	import type { DeviceSummary } from '$api/DeviceSummary';
	import type { DeviceListQuery } from '$api/DeviceListQuery';
	import { listDevices } from '#lib/api/devices.js';
	import { errorReason } from '#lib/api/client.js';
	import { createPagedList } from '#lib/app/paged-list.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { deviceOf } from '#lib/orders/view.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Section from '#lib/ui/Section.svelte';
	import History from '@lucide/svelte/icons/history';

	let {
		title,
		clientId,
		query = '',
		serialOnly = false,
		exclude,
		locked = false,
		onopen,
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
		// Уникальная строка страницы определяется доступным заказом. У самого устройства строковый ключ.
		return createPagedList<{ id: number; device: DeviceSummary }, DeviceListQuery>(
			async (request, signal) => {
				const page = await listDevices({ ...request, limit: 5 }, signal);
				return {
					total: page.total,
					items: page.items.map((device) => ({ id: device.anchor_id, device }))
				};
			}
		);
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
	const error = $derived(waiting ? null : results.error);
	const more = $derived(!waiting && results.total > results.rows.length);
	const cards = $derived(results.rows.filter((row) => row.device.id !== exclude));
</script>

{#if cards.length || error || showEmpty || more}
	<div class="devices" class:matching={serialOnly}>
		<Section {title} icon={History}>
			{#if cards.length}
				<ul aria-label={title}>
					{#each cards as { device: d } (d.id)}
						<li>
							<button class="entry" type="button" disabled={locked} onclick={() => onopen(d)}>
								<strong>{deviceOf(d) || ru.intake.device}</strong>
								{#if d.color || d.serial}<span
										>{[d.color, d.serial].filter(Boolean).join(' · ')}</span
									>{/if}
								<span class="num"
									>№ {d.anchor_id} · {formatDate(d.received_at)} · {t.visits(d.visit_count)}</span
								>
								{#if query && d.previous_serials.length}<span>{t.prior(d.previous_serials)}</span
									>{/if}
							</button>
							{#if d.open_order_id}<span class="open">{t.open(d.open_order_id)}</span>{/if}
							{#each d.active_warranties as term (term.order_id)}
								<span class="active"
									>№ {term.order_id} · {ru.intake.warrantyUntil(
										formatDate(term.until + 'T00:00:00')
									)}</span
								>
							{/each}
							{#if onpick}
								<div>
									<Button size="sm" disabled={locked} onclick={() => onpick?.(d)}>{t.pick}</Button>
								</div>
							{/if}
						</li>
					{/each}
				</ul>
			{:else if waiting || results.loading}<span role="status">{ru.common.loading}</span>
			{:else if showEmpty && !error}<span>Других устройств не найдено</span>{/if}
			{#if error}<span role="alert">{errorReason(error)}</span>{/if}
			{#if error || more}
				<Button
					size="sm"
					busy={results.loading}
					onclick={() => (results.rows.length ? results.loadMore() : results.load(params))}
				>
					{error ? ru.common.retry : 'Ещё устройства'}
				</Button>
			{/if}
		</Section>
	</div>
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
