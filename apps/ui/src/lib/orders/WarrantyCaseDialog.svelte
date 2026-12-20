<!-- «Принять по гарантии» of an issued order (spec 6.4): the complaint and the day the client came back,
     today by default. Ctrl/⌘+Enter accepts. The server's errors show at their fields; one about the
     status (no status «Принят по гарантии», the order is not issued) shows above the form. Once accepted,
     the warranty intake act is printed when its switch is on (the intake act's, kept on this computer). -->
<script lang="ts">
	import { untrack } from 'svelte';
	import type { DeviceHistory } from '$api/DeviceHistory';
	import { getOrder } from '#lib/api/orders.js';
	import { uncertainWrite } from './write-context.js';
	import { deviceHistory } from '#lib/api/devices.js';
	import { app } from '#lib/app/context.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { deviceOf } from '#lib/orders/view.js';
	import { newDraftKey } from '#lib/intake/draft.js';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import type { NewWarrantyCase } from '$api/NewWarrantyCase';
	import type { Order } from '$api/Order';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { isoDay, startOfDay } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { printSettings } from '#lib/print/settings.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import DateInput from '#lib/ui/DateInput.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	let {
		open = $bindable(false),
		order,
		onprepare,
		onreview,
		onaccept
	}: {
		open: boolean;
		order: Order | null;
		onprepare: () => Promise<boolean>;
		onreview: (fresh: Order) => void;
		onaccept: (c: NewWarrantyCase, expectedVersion: number) => Promise<void>;
	} = $props();

	const t = ru.order;
	const IDS = { complaint: 'warranty-complaint', at: 'warranty-date' } as const;
	type Key = keyof typeof IDS;

	const today = () => isoDay(serverClock.now());

	let complaint = $state('');
	let date = $state<string | null>(null);
	let max = $state('');
	let dateInvalid = $state(false);
	/** «Принять» was pressed: an empty complaint shows as an error from now on. */
	let tried = $state(false);
	let serverErrors = $state<Partial<Record<Key, string>>>({});
	let failure = $state<string | null>(null);
	let busy = $state(false);
	let requestKey = '';
	let uncertain = $state.raw<{ data: NewWarrantyCase; version: number } | null>(null);
	let replacement = $state.raw<Order | null>(null);
	const locked = $derived(busy || uncertain !== null);
	let confirmed = $state(false);
	let attempt = $state(0);
	let history = $state.raw<DeviceHistory | null>(null);
	let loadError = $state('');
	const sourceId = $derived(order?.id);
	const anchor = $derived(history?.visits.find((v) => v.order_id === sourceId));
	const canDate = $derived(app.can('order_dates_edit'));
	$effect(() => {
		if (!open || !sourceId) return;
		const id = sourceId;
		void attempt;
		const controller = new AbortController();
		const { signal } = controller;
		history = null;
		replacement = null;
		confirmed = false;
		loadError = '';
		async function load() {
			if (!(await onprepare())) throw new Error('Сначала сохраните изменения исходного заказа');
			if (signal.aborted) return;
			const data = await deviceHistory(id, { client_id: order?.client_id }, signal);
			if (signal.aborted) return;
			const visit = data.visits.find((v) => v.order_id === id);
			if (visit?.can_reference && visit.version !== order?.version) {
				const latest = await getOrder(id, signal);
				if (signal.aborted) return;
				if (latest?.id !== id || latest.version !== visit.version)
					throw new Error('Исходный заказ снова изменился. Обновите данные для сверки.');
				replacement = latest;
			}
			history = data;
		}
		void untrack(load).catch((e) => {
			if (!signal.aborted) loadError = e instanceof Error ? e.message : errorMessage(e);
		});
		return () => controller.abort();
	});

	// Every opening starts empty, with today.
	$effect.pre(() => {
		if (!open) return;
		untrack(() => {
			complaint = '';
			requestKey = newDraftKey();
			uncertain = null;
			max = today();
			date = max;
			dateInvalid = false;
			tried = false;
			serverErrors = {};
			failure = null;
			busy = false;
		});
	});

	const missing = $derived({ complaint: complaint.trim() === '', at: date === null });
	const errors = $derived<Partial<Record<Key, string>>>({
		complaint: tried && missing.complaint ? t.complaintRequired : serverErrors.complaint,
		at: tried && missing.at && !dateInvalid ? ru.fields.dateError : serverErrors.at
	});

	function drop(k: Key) {
		if (serverErrors[k]) serverErrors = { ...serverErrors, [k]: undefined };
	}

	async function accept() {
		if (busy || !order) return;
		tried = true;
		const first = missing.complaint ? 'complaint' : missing.at || dateInvalid ? 'at' : null;
		if (first) {
			document.getElementById(IDS[first])?.focus();
			return;
		}
		if (!history || !anchor?.can_reference || anchor.version !== order.version) return;
		if (history.device.open_order_id && !confirmed) {
			failure = 'Подтвердите новый приём при наличии открытого заказа';
			return;
		}
		busy = true;
		serverErrors = {};
		failure = null;
		const c: NewWarrantyCase = {
			complaint: complaint.trim(),
			request_key: requestKey,
			device_id: history.device.id,
			device_version: history.device.version,
			confirm_open: confirmed
		};
		// Today is «now» on the server; another day is that day.
		if (canDate && date !== null && date !== today()) c.at = startOfDay(date);
		// Повторяем только тот запрос, ответ на который потерян, в том числе при смене дня.
		const sent = uncertain ?? { data: c, version: anchor.version };
		try {
			await onaccept(sent.data, sent.version);
		} catch (e) {
			if (uncertainWrite(e)) {
				uncertain = sent;
				failure =
					'Ответ не получен. Заказ мог сохраниться. Чтобы проверить, повторите приём с теми же данными.';
				return;
			}
			uncertain = null;
			if (e instanceof ApiError && e.code === 'conflict') {
				attempt++;
				failure =
					'Заказ не создан. История устройства изменилась. Сверьте данные перед повторным приёмом.';
				return;
			}
			const fields = e instanceof ApiError && e.code === 'validation' ? (e.body?.fields ?? []) : [];
			const shown: Partial<Record<Key, string>> = {};
			const above: string[] = [];
			for (const f of fields) {
				if (f.field === 'complaint' || f.field === 'malfunction') shown.complaint ??= f.message;
				else if (canDate && (f.field === 'at' || f.field === 'received_at')) shown.at ??= f.message;
				else above.push(f.message);
			}
			serverErrors = shown;
			const known = Object.keys(shown) as Key[];
			if (above.length > 0) failure = above.join('. ');
			else if (known.length === 0) failure = errorMessage(e);
			if (known.length > 0) document.getElementById(IDS[known[0]!])?.focus();
		} finally {
			busy = false;
		}
	}

	$effect(() => {
		if (open) return submitShortcut(() => void accept());
	});
</script>

<Dialog bind:open dismissible={!busy} title={t.warrantyTitle(order?.id ?? 0)} size="lg">
	<div class="body">
		<div>
			Откроется новый заказ на проверку. Выдача и оплата заказа № {order?.id} сохранятся.
			{#if anchor?.warranty_until}
				{@const date = formatDate(anchor.warranty_until)}
				<strong
					>{anchor.warranty_until < today()
						? ru.devices.warrantyExpired(date)
						: ru.devices.warrantyUntil(date)}</strong
				>
			{:else if order?.warranty}<strong>{order.warranty}</strong>{/if}
		</div>
		{#if history}
			<strong class="identity"
				>{[
					deviceOf(history.device),
					history.device.color,
					history.device.serial || ru.devices.noSerial
				]
					.filter(Boolean)
					.join(' · ')}</strong
			>
		{/if}
		{#if loadError}
			<Callout tone="danger"
				>{loadError}
				{#snippet actions()}<Button size="sm" onclick={() => attempt++}>{ru.common.retry}</Button
					>{/snippet}
			</Callout>
		{:else if !history}<span role="status">{ru.common.loading}</span>
		{:else if history.device.open_order_id}
			<Checkbox
				label={`Создать ещё один заказ, хотя № ${history.device.open_order_id} ещё открыт`}
				disabled={locked}
				bind:checked={confirmed}
			/>
		{/if}
		{#if anchor && !anchor.can_reference}
			<Callout tone="warning"
				>Исходный заказ больше недоступен для проверки гарантии. Проверьте выдачу.</Callout
			>
		{:else if anchor && anchor.version !== order?.version}
			<Callout tone="warning">
				Исходный заказ изменился. Сверьте данные перед приёмом.
				{#if replacement && replacement.client_id !== order?.client_id}
					<div>
						Клиент изменился. Обращение будет создано для клиента № {replacement.client_id}.
					</div>
				{/if}
				<div class="identity">
					{[anchor.status, anchor.details?.work_done, anchor.details?.warranty]
						.filter(Boolean)
						.join(' · ')}
				</div>
				{#snippet actions()}
					{#if replacement}
						<Button
							size="sm"
							disabled={locked}
							onclick={() => {
								if (!replacement) return;
								onreview(replacement);
								failure = null;
								confirmed = false;
							}}>Подтвердить изменения</Button
						>
					{:else}
						<Button size="sm" disabled={locked} onclick={() => attempt++}>{ru.common.retry}</Button>
					{/if}
				{/snippet}
			</Callout>
		{/if}
		{#if failure}<Callout tone="danger">{failure}</Callout>{/if}
		<Textarea
			id={IDS.complaint}
			disabled={locked}
			label={t.complaint}
			help={ru.help.order.complaint}
			required
			bind:value={
				() => complaint,
				(v) => {
					complaint = v;
					drop('complaint');
				}
			}
			error={errors.complaint}
		/>
		{#if canDate}<DateInput
				id={IDS.at}
				disabled={locked}
				label={t.warrantyDate}
				required
				{max}
				bind:value={
					() => date,
					(v) => {
						date = v;
						drop('at');
					}
				}
				bind:invalid={dateInvalid}
				error={errors.at}
			/>{/if}
	</div>
	{#snippet footer()}
		<!-- At the bottom, left of the buttons (spec 6.5); Ctrl/⌘+Enter on it still submits. -->
		<div class="print">
			<Switch
				label={ru.print.onWarranty}
				bind:checked={
					() => printSettings.onIntake.act, (v) => printSettings.set({ onIntake: { act: v } })
				}
			/>
		</div>
		<div class="buttons">
			<Button disabled={busy} onclick={() => (open = false)}>{ru.common.cancel}</Button>
			<Button
				variant="primary"
				shortcut="Mod+Enter"
				{busy}
				disabled={!anchor?.can_reference || anchor.version !== order?.version}
				onclick={() => void accept()}>{t.warrantyAccept}</Button
			>
		</div>
	{/snippet}
</Dialog>

<style>
	/* The switch on the left, the buttons on the right; a narrow footer puts the buttons, together, on a
	   line of their own. */
	.print {
		margin-inline-end: auto;
	}
	.buttons {
		display: flex;
		gap: var(--space-2);
		margin-inline-start: auto;
	}
	.identity {
		overflow-wrap: anywhere;
	}
	.body {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
</style>
