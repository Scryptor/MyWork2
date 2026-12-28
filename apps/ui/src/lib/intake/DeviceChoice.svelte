<script lang="ts">
	import { untrack } from 'svelte';
	import type { DeviceHistory } from '$api/DeviceHistory';
	import { deviceHistory } from '#lib/api/devices.js';
	import { errorReason } from '#lib/api/client.js';
	import { app } from '#lib/app/context.svelte.js';
	import { formatDate, isoDay } from '#lib/format/date.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { deviceOf } from '#lib/orders/view.js';
	import { deviceWindow } from '#lib/devices/history.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { unlinkDevice, type IntakeDraft } from './draft.js';

	let {
		draft = $bindable(),
		revision,
		onopen
	}: { draft: IntakeDraft; revision: number; onopen: (id: number) => void } = $props();
	let history = $state.raw<DeviceHistory | null>(null);
	let error = $state('');
	let retry = $state(0);
	const anchor = $derived(draft.deviceAnchor);
	const client = $derived(draft.clientId ?? 0);
	const t = ru.devices;
	let previousClient: number | undefined;
	$effect(() => {
		const id = anchor;
		const clientId = client;
		if (previousClient !== undefined && previousClient !== clientId) {
			// Прежний выбор относился к другому владельцу. Не отправляем его даже во время загрузки.
			untrack(() => {
				if (draft.device?.related_order_id) relate(null);
			});
		}
		previousClient = clientId;
		void revision;
		void retry;
		history = null;
		error = '';
		if (!id) return;
		const ctl = new AbortController();
		deviceHistory(id, { client_id: clientId }, ctl.signal).then(
			(h) => {
				if (ctl.signal.aborted || id !== anchor || clientId !== client) return;
				history = h;
				// В старом черновике могло остаться автоматически выбранное чужое основание.
				const source = draft.device?.related_order_id;
				if (
					source &&
					!confirmed(source) &&
					h.visits.some((v) => v.order_id === source && v.other_client)
				) {
					relate(null);
				}
			},
			(e) => {
				if (!ctl.signal.aborted) error = errorReason(e);
			}
		);
		return () => ctl.abort();
	});
	const card = $derived(history?.device);
	// Номер из черновика может относиться к другому владельцу. Его принадлежность
	// подтверждает только актуальная история, запрошенная для выбранного клиента.
	export function ownOpenOrder(id: number) {
		return (
			previousClient === client &&
			card?.id === draft.device?.device_id &&
			history?.visits.some((visit) => visit.order_id === id && !visit.other_client)
		);
	}
	const stale = $derived(
		card && (card.id !== draft.device?.device_id || card.version !== draft.device.device_version)
	);
	const edited = $derived(
		card &&
			(card.serial !== draft.serial ||
				(app.serialKindSupported && (card.serial_kind ?? null) !== draft.serialKind) ||
				card.model !== draft.model ||
				card.brand !== draft.brand ||
				card.device_type !== draft.deviceType ||
				card.color !== draft.color)
	);
	const sources = $derived((history?.visits ?? []).filter((v) => v.can_reference));
	const own = $derived(sources.filter((v) => !v.other_client));
	const choices = $derived(draft.device?.warranty ? sources : own);
	const options = $derived(
		choices.map((v) => ({
			value: v.order_id,
			label: v.other_client
				? t.otherSource(v.order_id)
				: [
						`№ ${v.order_id}`,
						formatDate(v.issued_at ?? v.received_at),
						v.details?.work_done || v.details?.malfunction || v.status
					].join(' · ')
		}))
	);
	const selected = $derived(choices.find((v) => v.order_id === draft.device?.related_order_id));
	function confirmed(id: number) {
		const source = draft.confirmedSource;
		return (
			draft.device?.warranty &&
			source?.orderId === id &&
			source.clientId === draft.clientId &&
			source.deviceId === draft.device.device_id
		);
	}

	// Проверка принадлежит текущему ответу истории. Состояние загрузки в черновик не записываем.
	export function sourceReady() {
		return (
			previousClient === client &&
			card?.id === draft.device?.device_id &&
			!!selected &&
			(!selected.other_client || confirmed(selected.order_id))
		);
	}
	const modes = $derived([
		{ value: 'separate', label: 'Новый ремонт' },
		{ value: 'repeat', label: t.repeated, disabled: !own.length },
		...(app.can('orders_edit')
			? [{ value: 'warranty', label: t.pending, disabled: !sources.length || !!draft.prepayment }]
			: [])
	]);
	const mode = $derived(
		draft.device?.warranty
			? 'warranty'
			: draft.device?.related_order_id || draft.needsSource
				? 'repeat'
				: 'separate'
	);

	function changeMode(value: string | null) {
		if (!draft.device || !value) return;
		draft.device.warranty = value === 'warranty';
		if (value === 'separate') {
			relate(null);
			draft.needsSource = false;
		} else if (!selected) {
			const single = choices.length === 1 ? choices[0] : undefined;
			relate(single && !single.other_client ? single.order_id : null);
		}
	}

	function relate(id: number | null) {
		const d = draft.device;
		if (!d) return;
		const visit = choices.find((v) => v.order_id === id);
		d.related_order_id = visit?.order_id ?? null;
		draft.needsSource = !visit;
		draft.confirmedSource =
			visit?.other_client && d.warranty
				? { clientId: draft.clientId, deviceId: d.device_id, orderId: visit.order_id }
				: null;
		if (visit) d.related_version = visit.version;
		else delete d.related_version;
	}
	function refresh() {
		if (!card || card.id !== draft.device?.device_id) return;
		draft.device.device_version = card.version;
		draft.openDeviceOrder = card.open_order_id;
		draft.device.confirm_open = false;
		if (selected) relate(selected.order_id);
		else if (mode !== 'separate') relate(null);
	}
</script>

{#if draft.device && anchor}
	<div class="choice" id="intake-device-choice" role="region" aria-label="Выбранное устройство">
		<div class="row">
			<strong>Повторный приём · {card ? deviceOf(card) : '№ ' + anchor}</strong>
			<div class="tools">
				<Button
					size="sm"
					variant="ghost"
					onclick={() =>
						deviceWindow.open({ id: anchor!, clientId: client, onopen, viewOnly: true })}
					>{t.history}</Button
				>
				<Button size="sm" onclick={() => unlinkDevice(draft)}>Снять привязку</Button>
			</div>
		</div>
		{#if error}
			<Callout tone="danger"
				>{error}
				{#snippet actions()}<Button size="sm" onclick={() => retry++}>{ru.common.retry}</Button
					>{/snippet}
			</Callout>
		{:else if !history}<span role="status">{ru.common.loading}</span>
		{:else}
			{#if stale || (draft.device.related_order_id && selected?.version !== draft.device.related_version)}
				<Callout tone="warning"
					>Карточка изменилась. Сверьте сведения.
					{#if card?.id === draft.device.device_id}
						{#if card?.open_order_id}
							{ownOpenOrder(card.open_order_id) ? t.open(card.open_order_id) : t.hasOpenOrder}.
						{/if}
						<Button size="sm" onclick={refresh}>Обновить привязку</Button>
					{:else}
						Снимите привязку и выберите устройство заново.
					{/if}
				</Callout>
			{:else if edited}
				<p>
					Данные изменились. Заказ останется в истории выбранного аппарата. Если это другой
					экземпляр, снимите привязку.
				</p>
			{/if}
			{#if draft.openDeviceOrder}
				<Checkbox
					label={ownOpenOrder(draft.openDeviceOrder)
						? `Создать ещё один заказ, хотя № ${draft.openDeviceOrder} ещё открыт`
						: 'Создать ещё один заказ, хотя у устройства уже есть открытый заказ'}
					bind:checked={draft.device.confirm_open}
				/>
			{/if}
			{#if own.length || (app.can('orders_edit') && sources.length) || mode !== 'separate'}
				<Select label="Причина обращения" items={modes} bind:value={() => mode, changeMode} />
				{#if draft.prepayment}<span
						>Чтобы оформить проверку гарантии, сначала уберите предоплату.</span
					>{/if}
				{#if mode !== 'separate'}
					<Select
						label="Исходный заказ"
						required
						placeholder="Выберите ремонт"
						id="intake-device-source"
						items={options}
						bind:value={() => draft.device?.related_order_id ?? null, relate}
					/>
					{#if selected}
						{#if selected.warranty_until}
							{@const date = formatDate(selected.warranty_until)}
							<span
								>{selected.warranty_until < isoDay(serverClock.now())
									? t.warrantyExpired(date)
									: t.warrantyUntil(date)}</span
							>
						{:else if mode === 'warranty'}
							<span
								>{(!selected.other_client && selected.details?.warranty) ||
									'Срок не определён. Проверьте условия исходного ремонта.'}</span
							>
						{/if}
					{/if}
				{/if}
				{#if mode === 'warranty'}<span
						>После диагностики укажите решение в новом заказе. Оплата пока закрыта.</span
					>{/if}
			{/if}
		{/if}
	</div>
{/if}

<style>
	.choice {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		background: var(--accent-soft);
		padding: var(--space-3);
		border-radius: var(--radius-md);
		color: var(--text);
		overflow-wrap: anywhere;
	}
	.row,
	.tools {
		display: flex;
		align-items: center;
		justify-content: space-between;
		flex-wrap: wrap;
		gap: var(--space-1);
	}
	strong {
		color: var(--accent-text);
	}
	p,
	span {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
</style>
