<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import History from '@lucide/svelte/icons/history';
	import Plus from '@lucide/svelte/icons/plus';
	import type { DeviceAction } from '$api/DeviceAction';
	import type { DeviceHistory } from '$api/DeviceHistory';
	import type { DeviceSummary } from '$api/DeviceSummary';
	import { changeDevice, deviceHistory } from '#lib/api/devices.js';
	import { getOrder } from '#lib/api/orders.js';
	import { errorReason } from '#lib/api/client.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { intake } from '#lib/intake/intake.svelte.js';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import { deviceOf } from '#lib/orders/view.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import DeviceList from './DeviceList.svelte';
	import DeviceMatches from './DeviceMatches.svelte';
	import DeviceVisits from './DeviceVisits.svelte';
	import { deviceSerial, deviceWindow, type HistorySource } from './history.svelte.js';

	let { source: input }: { source: HistorySource } = $props();
	// Новый источник создаёт экземпляр с новым ключом. Обработчик выбора принадлежит этому окну и после закрытия.
	const source = untrack(() => input);
	const t = ru.devices;
	let history = $state.raw<DeviceHistory | null>(null);
	let target = $state.raw<DeviceHistory | null>(null);
	let fromMatch = $state(false);
	let error = $state('');
	let busy = $state(false);
	let writing = $state(false);
	let query = $state('');
	let note = $state('');
	let originalNote = $state('');
	type Mode = 'view' | 'note' | 'choose' | 'preview' | 'move' | 'merge' | 'detach';
	let mode = $state<Mode>('view');
	const editable = $derived(!!source.editor && app.can('orders_edit'));
	const anchor = $derived(history?.visits.find((v) => v.order_id === source.id));
	const canCompare = $derived(
		editable && !!source.clientId && anchor?.other_client === false && app.can('clients_merge')
	);
	const canSplit = $derived(
		!anchor?.related_order_id && !history?.visits.some((v) => v.related_order_id === source.id)
	);
	let live = true;
	const controller = new AbortController();
	onMount(() => {
		void reload();
		return () => {
			live = false;
			controller.abort();
		};
	});

	async function reload(keepNote = false) {
		busy = true;
		error = '';
		try {
			if (source.editor && !(await source.editor.flush())) {
				error = t.saveOrderFirst;
				return;
			}
			history = await deviceHistory(source.id, { client_id: source.clientId }, controller.signal);
			reset(keepNote);
		} catch (e) {
			error = errorReason(e);
		} finally {
			busy = false;
		}
	}
	function reset(keepNote = false) {
		target = null;
		fromMatch = false;
		query = '';
		error = '';
		if (!keepNote) mode = 'view';
	}
	async function preview(orderId: number, deviceId: string, version?: number) {
		busy = true;
		error = '';
		try {
			const h = await deviceHistory(
				orderId,
				{ client_id: source.clientId ?? 0 },
				controller.signal
			);
			if (
				h.device.id !== deviceId ||
				(version !== undefined &&
					!h.visits.some((v) => v.order_id === orderId && !v.other_client && v.version === version))
			) {
				error = t.changed;
				return;
			}
			target = h;
			fromMatch = version !== undefined;
			mode = 'preview';
		} catch (e) {
			error = errorReason(e);
		} finally {
			busy = false;
		}
	}
	async function change() {
		const ed = source.editor;
		if (!ed || !history || !anchor || busy) return;
		let action: DeviceAction;
		if (mode === 'note') action = { kind: 'note', text: note };
		else if (mode === 'detach') action = { kind: 'detach' };
		else if (target && (mode === 'move' || mode === 'merge'))
			action = { kind: mode, target_id: target.device.id, target_version: target.device.version };
		else return;
		const body = { device_id: history.device.id, device_version: history.device.version, action };
		error = '';
		busy = true;
		writing = true;
		try {
			await ed.run((v) => changeDevice(source.id, v, body), { expectedVersion: anchor.version });
			writing = false;
			if (live) await reload();
		} catch (e) {
			error = errorReason(e);
		} finally {
			writing = false;
			busy = false;
		}
	}
	async function again(d: DeviceSummary) {
		if (busy) return;
		if (source.onpick) {
			deviceWindow.close();
			source.onpick(d);
			return;
		}
		busy = true;
		try {
			const clientId = source.clientId ?? (await getOrder(source.id, controller.signal)).client_id;
			if (!live) return;
			deviceWindow.close();
			await tick();
			intake.open({ clientId, device: d });
		} catch (e) {
			error = errorReason(e);
		} finally {
			busy = false;
		}
	}
	function openOrder(id: number) {
		deviceWindow.close();
		if (source.onopen) source.onopen(id);
		else void orderPanel.open(id);
	}
	const confirmation = $derived(
		mode === 'merge'
			? 'Подтвердить объединение'
			: mode === 'move'
				? 'Подтвердить перенос'
				: 'Подтвердить отделение'
	);
	$effect(() => {
		if (mode === 'note' || mode === 'merge' || mode === 'move' || mode === 'detach')
			return submitShortcut(() => void change());
	});
</script>

<Dialog
	open={true}
	title={t.history}
	icon={History}
	size="lg"
	dismissible={!writing}
	onclose={() => deviceWindow.close()}
>
	<div class="stack">
		{#if error}
			<Callout tone="danger"
				>{error}
				{#snippet actions()}<Button size="sm" onclick={() => void reload(mode === 'note')}
						>{ru.common.retry}</Button
					>{/snippet}
			</Callout>
		{/if}
		{#if !history && busy}<p role="status">{ru.common.loading}</p>{/if}
		{#if history}
			{@const d = history.device}
			<div class="summary">
				<strong>{deviceOf(d) || ru.intake.device}</strong>
				<span
					>{[
						d.color,
						deviceSerial(d) || t.noSerial,
						history.serial_matches?.length ? t.linkedOrders(d.visit_count) : t.visits(d.visit_count)
					]
						.filter(Boolean)
						.join(' · ')}</span
				>
				{#if d.previous_serials.length}<span>{t.prior(d.previous_serials)}</span>{/if}
			</div>
			{#if mode === 'note'}
				{#if history.note !== originalNote}
					<Callout tone="warning">{t.noteChanged(history.note)}</Callout>
				{/if}
				<Textarea
					label={t.note}
					bind:value={note}
					minRows={4}
					disabled={busy}
					hint="Общая для всех приёмов этого аппарата. Не указывайте пароли или личные данные клиента."
				/>
			{:else if mode === 'view'}
				{#if history.note || editable}
					<div class="note">
						<div class="line">
							<strong>{t.note}</strong>
							{#if editable}<Button
									size="sm"
									variant="ghost"
									onclick={() => {
										note = history?.note ?? '';
										originalNote = note;
										mode = 'note';
									}}
									disabled={busy}>Изменить заметку</Button
								>{/if}
						</div>
						{#if history.note}<p>{history.note}</p>{/if}
					</div>
				{/if}
				<DeviceVisits
					visits={history.visits}
					current={source.editor ? source.id : undefined}
					onopen={openOrder}
				/>
				<DeviceMatches
					matches={history.serial_matches}
					onopen={openOrder}
					oncompare={canCompare
						? (row) => void preview(row.order_id, row.device_id, row.version)
						: undefined}
					{busy}
				/>
			{:else}
				<strong>Исходная карточка · заказы</strong>
				<DeviceVisits visits={history.visits} current={source.id} />
				{#if mode === 'choose'}
					{#if !canSplit}
						<Callout tone="info"
							>У заказа есть связанное обращение. Их можно перенести вместе, объединив карточки.</Callout
						>
					{:else if d.visit_count > 1}
						<div>
							<Button size="sm" disabled={busy} onclick={() => (mode = 'detach')}
								>Отделить заказ</Button
							>
						</div>
					{/if}
					<TextInput
						label="Найти другое устройство"
						placeholder="Номер заказа, IMEI, бренд или модель"
						bind:value={query}
						disabled={busy}
					/>
					{#if query.trim()}
						<DeviceList
							title="Найденные устройства"
							query={query.trim()}
							exclude={d.id}
							showEmpty
							locked={busy}
							onopen={(device) => void preview(device.anchor_id, device.id)}
						/>
					{/if}
				{:else if mode === 'detach'}
					<Callout tone="warning"
						>Заказ № {source.id} с его серийными номерами получит отдельную карточку. Заметка останется
						у прежнего устройства.</Callout
					>
				{:else if target}
					<strong
						>Выбранное устройство · {deviceOf(target.device)} · {deviceSerial(target.device) ||
							t.noSerial}</strong
					>
					<DeviceVisits visits={target.visits} />
					{#if mode === 'merge'}
						<Callout tone="warning"
							>Все перечисленные заказы будут относиться к одному аппарату. Обе заметки сохранятся.
							Клиенты, акты и расчёты останутся прежними.</Callout
						>
					{:else if mode === 'move'}
						<Callout tone="warning"
							>К выбранному аппарату будет перенесён только заказ № {source.id}. Его серийные номера
							перейдут вместе с ним.</Callout
						>
					{:else}
						{#if !canSplit && !app.can('clients_merge')}<Callout tone="info"
								>Для объединения обратитесь к сотруднику с правом объединять клиентов.</Callout
							>{/if}
						<div class="line">
							{#if canSplit && !fromMatch}<Button disabled={busy} onclick={() => (mode = 'move')}
									>Перенести заказ № {source.id}</Button
								>{/if}
							{#if app.can('clients_merge')}<Button disabled={busy} onclick={() => (mode = 'merge')}
									>Объединить карточки</Button
								>{/if}
						</div>
					{/if}
				{/if}
			{/if}
		{/if}
	</div>
	{#snippet footer()}
		<div class="line">
			{#if mode === 'view' && history}
				{@const d = history.device}
				{#if editable}<Button variant="ghost" disabled={busy} onclick={() => (mode = 'choose')}
						>Исправить привязку</Button
					>{/if}
				{#if !source.viewOnly && app.can('orders_create')}
					<Button icon={Plus} variant="primary" disabled={busy} onclick={() => void again(d)}
						>{source.onpick ? t.pick : t.again}</Button
					>
				{/if}
			{:else if mode !== 'view'}
				<Button
					disabled={busy}
					onclick={() => {
						if (mode === 'preview' && !fromMatch) {
							mode = 'choose';
							target = null;
						} else reset();
					}}>{ru.common.cancel}</Button
				>
				{#if mode === 'note'}<Button {busy} variant="primary" onclick={() => void change()}
						>Сохранить заметку</Button
					>
				{:else if mode !== 'preview' && mode !== 'choose'}<Button
						{busy}
						variant="primary"
						onclick={() => void change()}>{confirmation}</Button
					>{/if}
			{/if}
		</div>
	{/snippet}
</Dialog>

<style>
	.stack,
	.summary {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	.summary {
		gap: var(--space-1);
		color: var(--text-2);
	}
	.summary strong {
		font-size: var(--text-xl);
		color: var(--text);
	}
	.note {
		border-radius: var(--radius-md);
		background: var(--surface-2);
		padding: var(--space-2) var(--space-3);
	}
	p {
		margin: 0;
		white-space: pre-wrap;
	}
	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		flex-wrap: wrap;
		gap: var(--space-2);
		width: 100%;
	}
</style>
