<script lang="ts">
	import { untrack } from 'svelte';
	import type { NewOrderPayment } from '$api/NewOrderPayment';
	import type { PaymentMethod } from '$api/PaymentMethod';
	import PaymentFields from '#lib/ui/PaymentFields.svelte';
	import PaymentPoint from '#lib/cash/PaymentPoint.svelte';
	import { paymentPoint } from '#lib/cash/view.js';
	import type { Order } from '$api/Order';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { isoDay, parseLocalDateTime, formatTime, paymentTime } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import DateInput from '#lib/ui/DateInput.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { uncertainWrite } from './write-context.js';
	import type { MasterList } from './masters.js';

	let {
		open = $bindable(false),
		order,
		prepayment = false,
		balance,
		paid,
		decisionId,
		history = false,
		masters,
		verifying = false,
		onverify,
		onaccept
	}: {
		open: boolean;
		order: Order;
		prepayment?: boolean;
		balance: number | null;
		paid?: number | null;
		decisionId?: number | null;
		history?: boolean;
		masters: MasterList;
		verifying?: boolean;
		onverify?: () => Promise<string | null>;
		onaccept: (payment: Omit<NewOrderPayment, 'request_key'>) => Promise<void>;
	} = $props();

	const t = ru.order.payments;
	const uid = $props.id();
	const received = $derived(parseLocalDateTime(order.received_at));
	const min = $derived(received ? isoDay(received) : undefined);
	const items = $derived(
		masters && masters !== 'failed'
			? masters.filter((master) => master.active).map((master) => ({ value: master.display_name }))
			: []
	);
	let day = $state<string | null>(null);
	let max = $state('');
	let amount = $state<number | null>(null);
	let receivedBy = $state('');
	let method = $state<PaymentMethod>('cash');
	let point = $state<number | null>(null);
	let time = $state('');
	let invalidDay = $state(false);
	let invalidAmount = $state(false);
	let busy = $state(false);
	let checkOnly = $state(false);
	let expected: Pick<NewOrderPayment, 'expected_paid' | 'expected_decision' | 'expected_version'> =
		{};
	type Field = 'day' | 'amount' | 'received_by' | 'payment_time';
	let errors = $state<Partial<Record<Field, string>>>({});
	let failure = $state('');

	$effect.pre(() => {
		if (!open) return;
		untrack(() => {
			expected =
				paid == null
					? {}
					: {
							expected_paid: paid,
							expected_decision: decisionId ?? null,
							expected_version: order.version
						};
			const now = serverClock.now();
			max = isoDay(now);
			time = formatTime(now);
			method = 'cash';
			point = null;
			day = max;
			amount = !prepayment && balance !== null && balance > 0 ? balance : null;
			receivedBy = app.me.open_mode ? '' : app.me.name;
			invalidDay = false;
			invalidAmount = false;
			errors = {};
			failure = '';
			checkOnly = false;
		});
	});
	$effect(() => {
		if (open) return submitShortcut(() => void submit());
	});

	$effect(() => {
		if (!open || !checkOnly) return;
		const verify = () => void submit();
		window.addEventListener('online', verify);
		return () => window.removeEventListener('online', verify);
	});

	async function submit() {
		if (busy) return;
		if (checkOnly && onverify) {
			busy = true;
			try {
				failure = (await onverify()) ?? '';
				if (!failure) open = false;
			} catch (e) {
				failure = errorMessage(e);
			} finally {
				busy = false;
			}
			return;
		}
		errors = {};
		failure = '';
		if (!day || invalidDay)
			errors.day = invalidDay ? ru.fields.dateRangeError : ru.fields.dateError;
		if (amount === null || amount <= 0 || invalidAmount)
			errors.amount = invalidAmount ? ru.fields.moneyError : t.positive;
		if (!paymentTime(time)) errors.payment_time = ru.fields.timeError;
		if (errors.day || errors.amount || errors.payment_time || !day || amount === null) {
			document
				.getElementById(uid + (errors.day ? '-day' : errors.amount ? '-amount' : '-payment_time'))
				?.focus();
			return;
		}
		busy = true;
		try {
			await onaccept({
				...expected,
				day,
				amount,
				received_by: receivedBy.trim(),
				payment_method: method,
				...paymentPoint(app.cashSupported, point),
				payment_time: paymentTime(time)
			});
			open = false;
		} catch (e) {
			checkOnly = !!onverify && uncertainWrite(e);
			const fields = e instanceof ApiError && e.code === 'validation' ? (e.body?.fields ?? []) : [];
			if (
				onverify &&
				e instanceof ApiError &&
				(e.status === 409 ||
					fields.some(
						(f) =>
							f.code === 'paid_changed' ||
							f.code === 'decision_changed' ||
							f.code === 'version_changed'
					))
			) {
				open = false;
				const failure = await onverify();
				toast.show({ message: failure ?? ru.settlement.conflict, tone: 'danger' });
				return;
			}
			for (const { field, message } of fields) {
				if (
					field === 'day' ||
					field === 'amount' ||
					field === 'received_by' ||
					field === 'payment_time'
				)
					errors[field] = message;
				else failure = message;
			}
			const first = Object.keys(errors)[0];
			if (first) document.getElementById(uid + '-' + first)?.focus();
			else if (!failure) failure = errorMessage(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog
	bind:open
	title={prepayment ? t.prepaymentTitle(order.id) : t.dialogTitle(order.id)}
	dismissible={!busy}
>
	<div class="form">
		{#if history}<Callout tone="info">{ru.settlement.realPayment}</Callout>{/if}
		{#if verifying || checkOnly}<Callout tone="info"
				>{verifying || busy ? t.verifying : t.verifyHint}</Callout
			>{/if}
		{#if failure}<Callout tone="danger">{failure}</Callout>{/if}
		<DateInput
			id={uid + '-day'}
			label={t.day}
			{min}
			{max}
			required
			disabled={busy || checkOnly}
			bind:value={
				() => day,
				(v) => {
					day = v;
					errors.day = undefined;
				}
			}
			bind:invalid={invalidDay}
			error={errors.day}
		/>
		<MoneyInput
			id={uid + '-amount'}
			label={t.amount}
			required
			disabled={busy || checkOnly}
			bind:value={
				() => amount,
				(v) => {
					amount = v;
					errors.amount = undefined;
				}
			}
			bind:invalid={invalidAmount}
			error={errors.amount}
		/>
		<PaymentFields
			id={uid + '-payment_time'}
			bind:method
			bind:time={
				() => time,
				(v) => {
					time = v;
					errors.payment_time = undefined;
				}
			}
			disabled={busy || checkOnly}
			error={errors.payment_time}
		/>
		<PaymentPoint bind:point fallback={order.service_point_id} disabled={busy || checkOnly} />
		<Combobox
			id={uid + '-received_by'}
			label={t.receivedBy}
			{items}
			disabled={busy || checkOnly}
			bind:value={
				() => receivedBy,
				(v) => {
					receivedBy = v;
					errors.received_by = undefined;
				}
			}
			error={errors.received_by}
		/>
	</div>
	{#snippet footer()}
		<Button disabled={busy} onclick={() => (open = false)}>{ru.common.cancel}</Button>
		<Button variant="primary" shortcut="Mod+Enter" {busy} onclick={() => void submit()}
			>{checkOnly ? t.verify : t.accept}</Button
		>
	{/snippet}
</Dialog>

<style>
	.form {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
</style>
