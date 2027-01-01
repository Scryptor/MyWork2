<script lang="ts">
	import { getAbortSignal } from 'svelte';
	import History from '@lucide/svelte/icons/history';
	import MonitorSmartphone from '@lucide/svelte/icons/monitor-smartphone';
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import type { DeviceHistory } from '$api/DeviceHistory';
	import type { DeviceSummary } from '$api/DeviceSummary';
	import { errorReason } from '#lib/api/client.js';
	import { deviceHistory } from '#lib/api/devices.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { deviceOf } from '#lib/orders/view.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import InfiniteList from '#lib/ui/InfiniteList.svelte';
	import Section from '#lib/ui/Section.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import DeviceMatches from './DeviceMatches.svelte';
	import DeviceVisits from './DeviceVisits.svelte';
	import { devicePages, deviceSerial } from './history.svelte.js';

	let {
		clientId,
		onpick,
		onopen,
		onclose,
		locked = false
	}: {
		clientId: number;
		onpick?: (device: DeviceSummary) => void;
		onopen: (id: number) => void;
		/** В отдельном окне перед выбором или переходом возвращаем фокус на кнопку списка. */
		onclose?: () => void;
		locked?: boolean;
	} = $props();

	const t = ru.devices;
	let search = $state('');
	let reload = $state(0);
	let retry = $state(0);
	let chosen = $state.raw<DeviceSummary | null>(null);
	let history = $state.raw<DeviceHistory | null>(null);
	let error = $state('');
	let changed = $state(false);
	const term = $derived(search.trim());
	const query = $derived({ client_id: clientId, q: term || undefined });
	const results = $derived.by(() => {
		// В течение задержки ввода прежняя выдача уже не принадлежит новому запросу.
		void query;
		void reload;
		return devicePages(20);
	});
	let requested = $state.raw<typeof results>();

	$effect(() => {
		const list = results;
		const params = query;
		const timer = setTimeout(
			() => {
				requested = list;
				list.load(params);
			},
			params.q ? 250 : 0
		);
		return () => {
			clearTimeout(timer);
			list.dispose();
		};
	});

	// Дозагрузка сохраняет выбор. Первая строка нового поиска выбирается автоматически.
	const selected = $derived(
		results.rows.find((row) => row.device === chosen)?.device ?? results.rows[0]?.device
	);
	$effect(() => {
		const device = selected;
		void retry;
		history = null;
		error = '';
		changed = false;
		if (!device) return;
		const signal = getAbortSignal();
		deviceHistory(device.anchor_id, { client_id: clientId }, signal).then(
			(data) => {
				if (signal.aborted) return;
				const visits = data.visits.filter((visit) => !visit.other_client);
				// За время выбора коллега мог принять аппарат ещё раз или исправить номер.
				// Совпадения рассчитаны по заказу из списка, он должен остаться актуальным.
				if (
					data.device.id !== device.id ||
					data.device.anchor_id !== device.anchor_id ||
					data.device.version !== device.version ||
					!visits.some((v) => v.order_id === device.anchor_id)
				) {
					changed = true;
					return;
				}
				history = { ...data, visits };
			},
			(reason) => {
				if (!signal.aborted) error = errorReason(reason);
			}
		);
	});

	function pick() {
		if (locked || !onpick || !history || history.device.id !== selected?.id) return;
		onclose?.();
		onpick(history.device);
	}

	function openOrder(id: number) {
		onclose?.();
		onopen(id);
	}

	// В списке гарантированно известен только заказ этого клиента, через который найден аппарат.
	function openRepair(device: DeviceSummary) {
		const id = device.open_order_id;
		if (!id) return '';
		return id === device.anchor_id ||
			(history?.device.id === device.id && history.visits.some((visit) => visit.order_id === id))
			? t.open(id)
			: t.hasOpenOrder;
	}
</script>

{#snippet content()}
	<div class="search">
		<TextInput
			type="search"
			ariaLabel={t.search}
			placeholder={t.placeholder}
			autocomplete="off"
			bind:value={search}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
		</TextInput>
		{#if results.rows.length}
			<span class="count num" role="status">{t.found(results.rows.length, results.total)}</span>
		{/if}
	</div>
	<div class="columns" class:narrow={display.narrow} class:empty={!selected}>
		<div class="results">
			{#if results.rows.length}
				<InfiniteList
					items={results.rows}
					key={(row) => row.device.id}
					ariaLabel={t.clientDevices}
					onendreached={!results.error && !results.loading && results.rows.length < results.total
						? results.loadMore
						: undefined}
				>
					{#snippet item(row)}
						{@const d = row.device}
						<button
							type="button"
							class="device"
							aria-pressed={selected === d}
							onclick={() => (chosen = d)}
						>
							<strong
								>{[deviceOf(d) || ru.intake.device, d.color].filter(Boolean).join(' · ')}</strong
							>
							<span class="num"
								>{deviceSerial(d) || t.noSerial} · № {d.anchor_id} · {formatDate(
									d.received_at
								)}</span
							>
							{#if term && d.previous_serials.length}<span>{t.prior(d.previous_serials)}</span>{/if}
							{#if d.open_order_id}<span class="open">{openRepair(d)}</span>{/if}
						</button>
					{/snippet}
				</InfiniteList>
			{:else if !results.error}
				<p role="status">
					{requested !== results || results.loading
						? ru.common.loading
						: term
							? t.noMatches
							: t.none}
				</p>
			{/if}
			{#if results.error}
				<p role="alert">{results.error}</p>
			{/if}
			{#if results.error || results.rows.length < results.total}
				<div class="actions">
					<Button
						size="sm"
						busy={results.loading}
						onclick={() => (results.rows.length ? results.loadMore() : results.load(query))}
						>{results.error ? ru.common.retry : t.more}</Button
					>
				</div>
			{/if}
		</div>
		{#if selected}
			{#key selected}
				<div class="repairs">
					<Section title={t.repairs} region icon={History}>
						{#if changed || error}
							<span role="alert">{changed ? t.changed : error}</span>
							<div>
								<Button size="sm" onclick={() => (changed ? reload++ : retry++)}>
									{changed ? t.refresh : ru.common.retry}
								</Button>
							</div>
						{:else if history}
							{@const d = history.device}
							<div class="summary">
								<strong
									>{[deviceOf(d) || ru.intake.device, d.color].filter(Boolean).join(' · ')}</strong
								>
								<span class="num">{deviceSerial(d) || t.noSerial}</span>
								{#if d.open_order_id}<span class="open">{openRepair(d)}</span>{/if}
							</div>
							<DeviceVisits visits={history.visits} onopen={openOrder} />
							<DeviceMatches matches={history.serial_matches} onopen={openOrder} />
						{:else}
							<span role="status">{ru.common.loading}</span>
						{/if}
					</Section>
				</div>
			{/key}
		{/if}
	</div>
{/snippet}

{#snippet repeatOrder()}
	{#if onpick && history && selected}
		<Button
			icon={Plus}
			variant={onclose ? 'primary' : 'secondary'}
			size={onclose ? 'md' : 'sm'}
			disabled={locked}
			onclick={pick}>{t.again}</Button
		>
	{/if}
{/snippet}

{#if onclose}
	<Dialog open={true} title={t.all} size="xl" {onclose}>
		{@render content()}
		{#snippet footer()}
			<Button aria-label={t.closeList} onclick={onclose}>{ru.common.close}</Button>
			{@render repeatOrder()}
		{/snippet}
	</Dialog>
{:else}
	<Section region title={t.clientDevices} icon={MonitorSmartphone} actions={repeatOrder}>
		<div class="embedded">{@render content()}</div>
	</Section>
{/if}

<style>
	.embedded {
		--device-height: clamp(16rem, 100dvh - 16rem, 52rem);
		margin: 0 calc(-1 * var(--space-3)) calc(-1 * var(--space-3));
	}
	.embedded .search {
		padding: 0 var(--space-3) var(--space-3);
	}
	.embedded .search :global(.field) {
		flex-basis: 22rem;
	}
	.search {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.search :global(.field) {
		flex: 1 1 20rem;
	}
	.count,
	.device,
	.summary,
	p {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.columns {
		display: grid;
		grid-template-columns: minmax(0, 9fr) minmax(0, 11fr);
		min-height: var(--device-height, min(60vh, 30rem));
		overflow-wrap: anywhere;
	}
	.empty {
		grid-template-columns: minmax(0, 1fr);
	}
	.embedded .empty {
		min-height: 0;
	}
	.results {
		--list-gap: 0px;
	}
	.results,
	.repairs {
		max-height: var(--device-height, min(60vh, 30rem));
		overflow-y: auto;
		overscroll-behavior: contain;
	}
	.repairs {
		padding: var(--space-4);
		border-inline-start: 1px solid var(--border);
	}
	.narrow {
		grid-template-columns: minmax(0, 1fr);
		min-height: 0;
	}
	.narrow .results {
		max-height: 31vh;
	}
	.narrow .repairs {
		max-height: none;
		overflow: visible;
		border-inline-start: 0;
		border-top: 1px solid var(--border);
	}
	.device,
	.summary {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-1);
	}
	.device {
		width: 100%;
		text-align: left;
		cursor: pointer;
		padding: var(--space-3) var(--space-4);
		background: transparent;
		border: 0;
		border-bottom: 1px solid var(--border);
		outline-offset: calc(-1 * var(--space-1));
	}
	.device:hover {
		background: var(--surface-2);
	}
	strong {
		color: var(--text);
		font-size: var(--text-md);
	}
	.device[aria-pressed='true'] {
		background: var(--accent-soft);
		box-shadow: inset var(--space-1) 0 0 var(--accent);
	}
	.device[aria-pressed='true'] strong {
		color: var(--accent-text);
	}
	.open {
		color: var(--warning-text);
	}
	p,
	.actions {
		margin: var(--space-3) var(--space-4);
	}
	[role='alert'] {
		color: var(--danger-text);
	}
</style>
