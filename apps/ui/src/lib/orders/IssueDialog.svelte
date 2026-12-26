<!-- Выбор печати действует только на эту выдачу. Обе кнопки используют одну проверку полей и оплаты. -->
<script lang="ts" module>
	import type { PaymentMethod } from '$api/PaymentMethod';
	import type { IssueRequest } from '$api/IssueRequest';
	import type { IssueSettlement } from '$api/IssueSettlement';
	import type { BuyoutRequest } from '$api/BuyoutRequest';
	import type { PriceAdjustment } from '$api/PriceAdjustment';
	import type { NoRepairOutcome } from '$api/NoRepairOutcome';
	import type { WithoutRepair } from '$api/WithoutRepair';
	import type { Order } from '$api/Order';
	export type RepairValues = Pick<
		Order,
		'work_done' | 'master_user_id' | 'final_price' | 'discount_rule' | 'urgency_rule' | 'warranty'
	>;
	export type IssueValues = Pick<
		IssueRequest,
		'payment_method' | 'payment_time' | 'payment_point_id'
	> & {
		printAct: boolean;
		payment: number | null;
		copies?: number;
	} & (
			| (RepairValues & { without_repair?: never; buyout?: never; settlement?: IssueSettlement })
			| { without_repair: WithoutRepair; buyout?: never; settlement?: IssueSettlement }
			| { buyout: BuyoutRequest; without_repair?: never; settlement?: never }
		);
</script>

<script lang="ts">
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import Printer from '@lucide/svelte/icons/printer';
	import { display } from '#lib/design/prefs.svelte.js';
	import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import { tick, untrack } from 'svelte';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import IssueWorkPicker from './IssueWorkPicker.svelte';
	import Kbd from '#lib/ui/Kbd.svelte';
	import IssuePayment from './IssuePayment.svelte';
	import PaymentPoint from '#lib/cash/PaymentPoint.svelte';
	import { paymentPoint } from '#lib/cash/view.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { formatTime, paymentTime } from '#lib/format/date.js';
	import { app } from '#lib/app/context.svelte.js';
	import { isMac, submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatMoney, adjustmentText } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import { canPrintDirectly } from '#lib/print/platform.js';
	import { COPIES, printSettings } from '#lib/print/settings.svelte.js';
	import Tooltip from '#lib/ui/Tooltip.svelte';
	import { mergeTriggerProps } from '#lib/ui/merge-props.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import AdjustmentInput from '#lib/ui/AdjustmentInput.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import {
		orderMasterChoices,
		masterName,
		masterOf,
		masterValue,
		type MasterList
	} from './masters.js';
	import { mergeRemote, sameValue } from './merge.js';
	import { deviceOf, isNoWarranty, issueWarranty, orderTotal } from './view.js';

	let {
		open = $bindable(false),
		order,
		clientName,
		paid,
		issuedNotice = null,
		paymentError = null,
		onretry,
		dictionaries,
		defaultWarranty,
		partWarranty,
		onissue
	}: {
		open: boolean;
		/** The order as the panel shows it, own unsaved values included. */
		order: Order | null;
		clientName?: string;
		paid: number | null;
		/** Пока оператор редактировал поля, заказ уже выдали. Осталось скопировать свои правки. */
		issuedNotice?: string | null;
		paymentError?: string | null;
		onretry: () => void | Promise<void>;
		/** `masters` is `null` until read: the chosen master then is not «(отключён)». */
		dictionaries: { masters: MasterList; warranty: string[]; work_done?: string[] };
		defaultWarranty: string;
		partWarranty?: string;
		/** Saves and issues; throws the server's error, which the dialog shows. */
		onissue: (values: IssueValues) => Promise<void>;
	} = $props();

	const t = ru.order;
	type Key = 'work' | 'master' | 'price' | 'discount' | 'urgency' | 'payment' | 'warranty';
	const IDS: Record<Key, string> = {
		work: 'issue-work',
		master: 'issue-master',
		price: 'issue-price',
		discount: 'issue-discount',
		urgency: 'issue-urgency',
		payment: 'issue-payment',
		warranty: 'issue-warranty'
	};
	/** Fields of the server's errors and where they are shown. */
	const SERVER_FIELDS: Record<string, Key> = {
		reason: 'work',
		diagnostic_price: 'price',
		work_done: 'work',
		master: 'master',
		master_user_id: 'master',
		final_price: 'price',
		discount: 'discount',
		discount_rule: 'discount',
		urgency_rule: 'urgency',
		payment: 'payment',
		warranty: 'warranty'
	};
	const masterOptions = $derived(
		order
			? orderMasterChoices(
					dictionaries.masters,
					app.can('order_master_assign'),
					app.me.user_id,
					order
				)
			: { items: [], disabled: true }
	);
	const warrantyItems = $derived(dictionaries.warranty.map((value) => ({ value })));

	let copies = $state(1);
	type Outcome = 'repaired' | 'buyout' | NoRepairOutcome;
	const canSettle = $derived(app.can('cash') && app.can('orders_edit'));
	const result = $derived(order?.device?.warranty_state);
	const free = $derived(result === 'covered');
	const outcomes = $derived(
		(Object.keys(t.issueOutcomes) as Outcome[])
			.filter((value) => {
				if (value === 'buyout') return canSettle && !result;
				if (result === 'no_fault') return value !== 'repaired';
				if (result === 'extras') return value === 'repaired';
				return true;
			})
			.map((value) => ({
				value,
				label: t.issueOutcomes[value]
			}))
	);
	let outcome = $state<Outcome>('repaired');
	const repaired = $derived(outcome === 'repaired');
	const buying = $derived(outcome === 'buyout');
	const receivedPart = $derived(order?.client_part_info?.pending ? null : order?.client_part_info);
	let buyoutAmount = $state<number | null>(null);
	let buyoutInvalid = $state(false);
	let buyoutReason = $state('');
	let reason = $state('');
	const explanation = $derived(buying ? buyoutReason : reason);
	let diagnostic = $state<number | null>(0);
	let diagnosticInvalid = $state(false);
	let waiving = $state(false);
	type Basis = keyof typeof t.waiverReasons;
	const reasons = (Object.keys(t.waiverReasons) as Basis[]).map((value) => ({
		value,
		label: t.waiverReasons[value]
	}));
	let basis = $state<Basis | null>(null);
	let comment = $state('');
	function resetWaiver() {
		waiving = false;
		basis = null;
		comment = '';
	}
	function chooseOutcome(next: Outcome | null) {
		if (!next || next === outcome) return;
		outcome = next;
		attempted = false;
		worksOpen = false;
		resetWaiver();
		resetPayment(true);
		serverErrors = {};
		failure = null;
	}
	let work = $state('');
	let worksOpen = $state(false);
	let attempted = $state(false);
	const detail = $derived(
		[order && deviceOf(order), !app.me.open_mode && t.issuing(app.me.name)]
			.filter(Boolean)
			.join(' · ')
	);

	function changeWork(value: string) {
		work = value;
		drop('work');
	}
	let master = $state<number | null>(null);
	let price = $state<number | null>(null);
	let discount = $state<PriceAdjustment>({ amount: 0 });
	let urgency = $state<PriceAdjustment>({ amount: 0 });
	let urgencyInvalid = $state(false);
	const total = $derived(
		repaired
			? orderTotal({ final_price: price, discount_rule: discount, urgency_rule: urgency })
			: diagnostic
	);
	let warranty = $state('');
	let method = $state<PaymentMethod | null>(null);
	let point = $state<number | null>(null);
	let time = $state<string | null>(null);
	let paymentField = $state(0);
	// undefined — весь остаток автоматически, null — оператор очистил поле.
	let enteredPayment = $state<number | null | undefined>();
	let paymentInvalid = $state(false);
	/** The money fields hold text that is not an amount: nothing is issued until it is fixed. */
	let priceInvalid = $state(false);
	let discountInvalid = $state(false);
	let serverErrors = $state<Partial<Record<Key, string>>>({});
	let failure = $state<string | null>(null);
	let pending = $state<'print' | 'withoutPrint' | null>(null);
	const busy = $derived(pending !== null);

	type Draft = {
		work: string;
		master: number | null;
		price: number | null;
		discount: PriceAdjustment;
		urgency: PriceAdjustment;
		warranty: string;
	};
	let baseline = $state.raw<Draft | null>(null);
	let unsaved = $state<Partial<Record<keyof Draft, string>>>({});

	const draftLabels = {
		work: t.workDone,
		master: t.master,
		price: t.finalPrice,
		discount: t.discount,
		urgency: t.urgency,
		warranty: t.warranty
	};
	function unsavedFields() {
		const mine = { work, master, price, discount, urgency, warranty };
		return (Object.keys(mine) as (keyof Draft)[]).flatMap((key) => {
			const value = !sameValue(mine[key], baseline?.[key]) ? draftText(key, mine) : unsaved[key];
			return value === undefined ? [] : [{ key, value }];
		});
	}

	function draftText(key: keyof Draft, draft: Draft) {
		const value = draft[key];
		if (value === null || value === '') return t.empty;
		if (typeof value === 'string') return value;
		if (typeof value === 'object') return adjustmentText(value);
		return key === 'master'
			? masterName(dictionaries.masters, value, ru.fields.masterNumber(value))
			: formatMoney(value);
	}

	function readOrder(afterConflict = false) {
		if (!order) return;
		resetWaiver();
		const fresh: Draft = {
			work: order.work_done,
			master: order.master_user_id,
			price: order.final_price,
			discount: order.discount_rule,
			urgency: order.urgency_rule,
			warranty: issueWarranty(order, defaultWarranty)
		};
		let next = fresh;
		if (afterConflict && baseline) {
			const mine = { work, master, price, discount, urgency, warranty };
			const local: Partial<Draft> = { ...mine };
			for (const key of Object.keys(mine) as (keyof Draft)[]) {
				if (sameValue(mine[key], baseline[key])) delete local[key];
			}
			// Если одно поле меняли оба, оставим свой вариант для копирования рядом с новым.
			for (const key of mergeRemote(baseline, local, fresh).conflicts) {
				unsaved[key] = draftText(key, mine);
				delete local[key];
			}
			next = { ...fresh, ...local };
		} else {
			unsaved = {};
		}
		baseline = fresh;
		priceInvalid = false;
		discountInvalid = false;
		urgencyInvalid = false;
		resetPayment(afterConflict);
		work = next.work;
		master = next.master;
		price = next.price;
		discount = next.discount;
		urgency = next.urgency;
		warranty = next.warranty;
	}

	function resetPayment(keepUnpaid: boolean) {
		// При смене результата MoneyInput может сохранить ошибочный текст и прежнее число.
		// Только сам ввод или явный выбор суммы снимает ошибку в открытом окне.
		if (keepUnpaid && (paymentInvalid || enteredPayment === null || enteredPayment === 0)) return;
		enteredPayment = undefined;
		paymentInvalid = false;
	}

	function setPayment(value: number | undefined) {
		enteredPayment = value;
		if (paymentInvalid) paymentField++;
		paymentInvalid = false;
		drop('payment');
	}

	// Every opening starts from the order as it is now.
	$effect.pre(() => {
		if (!open) return;
		untrack(() => {
			worksOpen = false;
			attempted = false;
			outcome = result === 'no_fault' ? 'diagnostics' : 'repaired';
			reason = result === 'no_fault' ? (order?.device?.conclusion ?? '') : '';
			buyoutAmount = null;
			buyoutInvalid = false;
			buyoutReason = '';
			diagnostic = 0;
			diagnosticInvalid = false;
			copies = printSettings.actCopies;
			method = null;
			point = null;
			time = null;
			serverErrors = {};
			failure = null;
			pending = null;
			readOrder();
		});
	});

	/** «Обязательно при выдаче» (spec 6.8): the settings give the whole set of what is required. */
	const needs = $derived(
		repaired
			? {
					work: app.settings.issue_required.includes('work_done'),
					master: app.settings.issue_required.includes('master'),
					price: app.settings.issue_required.includes('final_price'),
					warranty: app.settings.issue_required.includes('warranty')
				}
			: {
					work: true,
					master: (outcome !== 'declined' && !buying) || (diagnostic ?? 0) > 0,
					price: true,
					warranty: false
				}
	);
	const missing = $derived({
		work: needs.work && (repaired ? work : explanation).trim() === '',
		master: needs.master && master === null,
		price: needs.price && total === null,
		warranty: needs.warranty && warranty.trim() === ''
	});
	// После возврата в работу прежнее заключение можно скопировать. Оставленный
	// отдельной строкой признак отнесёт новый ремонт к отказам также и в отчёте.
	const previousNoRepair = $derived(
		repaired &&
			order?.work_done.startsWith(t.noRepairMarker + '\n') &&
			work.split(/[,;\r\n]/).some((part) => part.trim() === t.noRepairMarker)
	);
	const wrong = $derived(
		repaired
			? [
					...(priceInvalid ? [t.finalPrice] : []),
					...(discountInvalid ? [t.discount] : []),
					...(urgencyInvalid ? [t.urgency] : [])
				]
			: diagnosticInvalid
				? [t.diagnosticPrice]
				: []
	);
	// A wrong amount leaves the sum unknown.
	const pay = $derived(total !== null && paid !== null && wrong.length === 0 ? total - paid : null);
	const canCollect = $derived(app.can('cash') && pay !== null && pay > 0);
	const amount = $derived(enteredPayment === undefined ? pay : enteredPayment);
	const collecting = $derived(canCollect && !paymentInvalid && (amount ?? 0) > 0);
	const excess = $derived(!repaired && pay !== null && amount !== null && amount > pay);
	const balance = $derived(
		pay === null || (canCollect && paymentInvalid) ? null : pay - (collecting ? (amount ?? 0) : 0)
	);
	const owes = $derived(!buying && balance !== null && balance > 0);
	// Любое изменение расчёта требует заново подтвердить остаток, даже если итог совпал.
	$effect.pre(() => {
		void paid;
		void balance;
		void canSettle;
		resetWaiver();
	});
	const waiver = $derived.by<IssueSettlement | undefined>(() => {
		if (!owes || !waiving || !canSettle || !basis || (basis === 'other' && !comment.trim())) return;
		return {
			kind: 'waived',
			reason: [t.waiverReasons[basis], comment.trim()].filter(Boolean).join('. ')
		};
	});
	/** What stops the issue, in the order of the fields: an empty required field or a wrong amount. */
	const blocking = $derived<Record<Key, boolean>>({
		work: missing.work || previousNoRepair === true,
		master: missing.master,
		price: missing.price || (repaired ? priceInvalid : diagnosticInvalid),
		discount: repaired && discountInvalid,
		urgency: repaired && urgencyInvalid,
		payment: canCollect && (paymentInvalid || excess),
		warranty: missing.warranty
	});
	const disabled = $derived(
		busy ||
			paid === null ||
			(collecting && !method) ||
			(owes && waiving && !waiver) ||
			(buying &&
				(!canSettle ||
					buyoutInvalid ||
					(buyoutAmount ?? 0) <= 0 ||
					balance !== 0 ||
					Object.values(blocking).some(Boolean)))
	);
	const payLabel = $derived(
		pay !== null && pay < 0 ? (repaired ? t.payments.overpaid : t.refund) : t.toPay
	);
	const noWarranty = $derived(order !== null && isNoWarranty(order) && warranty === order.warranty);

	function drop(k: Key) {
		if (k === 'price' || k === 'discount' || k === 'urgency' || k === 'payment') resetWaiver();
		if (serverErrors[k]) serverErrors = { ...serverErrors, [k]: undefined };
	}

	// Подтверждение относится к одному расчёту. Смена заказа или суммы на другом
	// рабочем месте требует снова показать оператору актуальные данные.
	const terms = $derived(
		open && !issuedNotice && order && owes && !waiving
			? {
					id: order.id,
					version: order.version,
					client: order.client_id,
					clientName,
					paid,
					balance,
					amount: canCollect ? amount : 0,
					point,
					method,
					time,
					outcome
				}
			: null
	);
	let confirmation = $state.raw<{ printAct: boolean; terms: NonNullable<typeof terms> } | null>(
		null
	);
	$effect.pre(() => {
		if (confirmation && !sameValue(confirmation.terms, terms)) {
			failure = confirmation.terms.paid !== paid ? t.payments.changed : t.issueChanged;
			confirmation = null;
		}
	});

	function confirmDebt() {
		const choice = confirmation;
		confirmation = null;
		if (choice && sameValue(choice.terms, terms)) void issue(choice.printAct, true);
	}

	async function issue(printAct: boolean, confirmed = false) {
		if (disabled || issuedNotice || !order || paid === null || confirmation || worksOpen) return;
		attempted = true;
		const first = (Object.keys(blocking) as Key[]).find((k) => blocking[k]);
		if (first !== undefined) {
			document.getElementById(IDS[first])?.focus();
			return;
		}
		if (collecting && time !== null && !paymentTime(time)) {
			document.getElementById('issue-payment-time')?.focus();
			return;
		}
		if (terms && !confirmed) {
			confirmation = { printAct, terms };
			return;
		}
		const settlement: IssueSettlement | undefined = terms ? { kind: 'collectible' } : waiver;
		const shownPaid = paid;
		pending = printAct ? 'print' : 'withoutPrint';
		serverErrors = {};
		failure = null;
		try {
			const result =
				outcome === 'buyout'
					? {
							buyout: {
								amount: buyoutAmount!,
								reason: buyoutReason.trim(),
								diagnostic_price: diagnostic!,
								master_user_id: master
							}
						}
					: outcome === 'repaired'
						? {
								...(settlement && { settlement }),
								work_done: work.trim(),
								master_user_id: master,
								final_price: price,
								discount_rule: discount,
								urgency_rule: urgency,
								warranty: warranty.trim()
							}
						: {
								...(settlement && { settlement }),
								without_repair: {
									outcome,
									reason: reason.trim(),
									diagnostic_price: diagnostic ?? 0,
									master_user_id: master
								}
							};
			await onissue({
				...result,
				printAct,
				payment: collecting ? amount : null,
				...(collecting && method
					? {
							payment_method: method,
							...paymentPoint(app.cashSupported, point),
							payment_time: paymentTime(time ?? formatTime(serverClock.now()))
						}
					: {}),
				...(printAct && canPrintDirectly() ? { copies } : {})
			});
		} catch (e) {
			if (e instanceof ApiError && e.code === 'conflict') {
				await tick();
				if (!open || issuedNotice) return;
				readOrder(true);
				failure = t.issueChanged;
				await onretry();
				return;
			}
			const fields = e instanceof ApiError && e.code === 'validation' ? (e.body?.fields ?? []) : [];
			const stale = fields.find((f) => f.field === 'payment' && f.code === 'paid_changed');
			if (stale || paid !== shownPaid) {
				resetWaiver();
				resetPayment(true);
			}
			if (stale) {
				failure = stale.message;
				await onretry();
				return;
			}
			const shown: Partial<Record<Key, string>> = {};
			for (const f of fields) {
				const k = f.field === 'payment_time' ? 'payment' : SERVER_FIELDS[f.field];
				if (k) shown[k] ??= f.code === 'required_for_issue' ? t.required : f.message;
			}
			serverErrors = shown;
			const known = Object.keys(shown) as Key[];
			if (known.length > 0) document.getElementById(IDS[known[0]!])?.focus();
			else failure = errorReason(e);
		} finally {
			pending = null;
		}
	}

	$effect(() => {
		if (open && !issuedNotice) return submitShortcut(() => void issue(!buying));
	});
</script>

{#snippet previous(key: keyof Draft)}
	{#if unsaved[key] !== undefined}
		<Callout tone="warning" title={t.issueDraft}>
			<div class="previous">{unsaved[key]}</div>
		</Callout>
	{/if}
{/snippet}

<Dialog
	bind:open
	size={issuedNotice ? 'lg' : 'xl'}
	dismissible={!busy}
	title={t.issueTitle(order?.id ?? 0)}
	detail={display.phone ? undefined : detail}
	description={display.phone ? detail : undefined}
>
	{#if issuedNotice}
		<div class="issue">
			<Callout tone="warning">{issuedNotice}</Callout>
			<strong>{t.issueDraft}</strong>
			{#if !repaired}
				<div class="previous">
					{t.issueOutcomes[outcome]} · {formatMoney(diagnostic ?? 0)}<br />{explanation}
					{#if buying && buyoutAmount}<br />{t.buyoutAmount} {formatMoney(buyoutAmount)}{/if}
				</div>
			{/if}
			{#each unsavedFields() as field (field.key)}
				<div>
					<div class="muted">{draftLabels[field.key]}</div>
					<div class="previous">{field.value}</div>
				</div>
			{/each}
		</div>
	{:else if order}
		<div class="layout">
			<div class="issue">
				{#if failure}<Callout tone="danger">{failure}</Callout>{/if}
				{#if result}
					<Callout tone="info">{ru.devices[result]} · {order.device?.conclusion}</Callout>
				{/if}
				<div class="pair result">
					<Select
						label={t.issueResult}
						items={outcomes}
						bind:value={() => outcome, chooseOutcome}
						disabled={busy}
					/>
					<div class="amount">
						<Select
							id={IDS.master}
							label={t.master}
							required={needs.master}
							items={masterOptions.items}
							disabled={busy || masterOptions.disabled}
							bind:value={
								() => masterValue(master),
								(v) => {
									master = masterOf(v);
									drop('master');
								}
							}
							error={missing.master && (attempted || masterOptions.disabled)
								? masterOptions.disabled
									? t.masterRequiredLocked
									: t.required
								: serverErrors.master}
						/>
						{@render previous('master')}
					</div>
				</div>
				{#if outcome !== 'repaired'}
					{#if buying}
						<MoneyInput
							label={t.buyoutAmount}
							bind:value={buyoutAmount}
							bind:invalid={buyoutInvalid}
							required
							disabled={busy}
							hint={t.buyoutHint}
							error={!buyoutInvalid && buyoutAmount === 0 ? t.buyoutPositive : undefined}
						/>
					{/if}
					<Textarea
						id={IDS.work}
						disabled={busy}
						label={t.issueReasons[outcome]}
						focusShortcut={workspaceKeys.value.workDone}
						required
						bind:value={
							() => explanation,
							(v) => {
								if (buying) buyoutReason = v;
								else reason = v;
								drop('work');
							}
						}
						error={attempted && missing.work ? t.required : serverErrors.work}
						hint={buying ? undefined : t.withoutRepairHint}
					/>
					{#if !buying && order.work_done.trim()}
						<details class="muted">
							<summary>{t.replacedWork}</summary>
							<div class="previous">{order.work_done}</div>
						</details>
					{/if}
				{:else}
					<div class="work">
						<div class="work-head">
							<div class="caption">
								<label for={IDS.work}
									>{t.workDone}{#if needs.work}&nbsp;<span class="required">*</span>{/if}</label
								>
								{#if !display.phone}<Kbd shortcut={workspaceKeys.value.workDone} />{/if}
							</div>
							{#if dictionaries.work_done?.length}
								<IssueWorkPicker
									orderId={order.id}
									deviceType={order.device_type}
									items={dictionaries.work_done}
									bind:value={() => work, changeWork}
									bind:open={worksOpen}
									disabled={busy}
								/>
							{/if}
						</div>
						<Textarea
							id={IDS.work}
							minRows={3}
							maxRows={8}
							disabled={busy}
							placeholder={t.workHint}
							focusShortcut={workspaceKeys.value.workDone}
							required={needs.work}
							bind:value={() => work, changeWork}
							error={previousNoRepair
								? t.checkPreviousResult
								: attempted && missing.work
									? t.required
									: serverErrors.work}
						/>
					</div>
					{@render previous('work')}
				{/if}
				{#if repaired}
					<div class="prices">
						<div class="amount base">
							<MoneyInput
								id={IDS.price}
								disabled={busy || free}
								label={t.finalPrice}
								required={needs.price}
								bind:value={
									() => price,
									(v) => {
										price = v;
										drop('price');
									}
								}
								bind:invalid={priceInvalid}
								error={attempted && missing.price && !priceInvalid
									? t.required
									: serverErrors.price}
							/>
							{@render previous('price')}
						</div>
						<div class="amount">
							<AdjustmentInput
								id={IDS.discount}
								disabled={busy || free}
								label={t.discount}
								price={priceInvalid ? null : price}
								bind:value={
									() => discount,
									(v) => {
										discount = v;
										drop('discount');
									}
								}
								bind:invalid={discountInvalid}
								error={serverErrors.discount}
							/>
							{@render previous('discount')}
						</div>
						<div class="amount">
							<AdjustmentInput
								id={IDS.urgency}
								disabled={busy || free}
								label={t.urgency}
								price={priceInvalid ? null : price}
								urgency
								bind:value={
									() => urgency,
									(v) => {
										urgency = v;
										drop('urgency');
									}
								}
								bind:invalid={urgencyInvalid}
								error={serverErrors.urgency}
							/>
							{@render previous('urgency')}
						</div>
					</div>
				{:else}
					<MoneyInput
						id={IDS.price}
						disabled={busy || free}
						label={t.diagnosticPrice}
						required
						bind:value={
							() => diagnostic,
							(v) => {
								diagnostic = v;
								drop('price');
							}
						}
						bind:invalid={diagnosticInvalid}
						hint={buying ? t.buyoutDiagnosticHint : t.diagnosticHint}
						error={attempted && missing.price && !diagnosticInvalid
							? t.required
							: serverErrors.price}
					/>
				{/if}
				<div class="pair documents" class:single={!canPrintDirectly() || !repaired}>
					{#if repaired}
						<div class="amount">
							<Combobox
								id={IDS.warranty}
								label={receivedPart ? t.workWarranty : t.warranty}
								required={needs.warranty}
								items={warrantyItems}
								hint={noWarranty ? t.noWarranty : undefined}
								bind:value={
									() => warranty,
									(v) => {
										warranty = v;
										drop('warranty');
									}
								}
								error={attempted && missing.warranty ? t.required : serverErrors.warranty}
							/>
							{@render previous('warranty')}
						</div>
					{/if}
					{#if !buying && canPrintDirectly()}
						<QuantityInput
							label={ru.print.actCopies}
							help={ru.print.oneJob}
							min={COPIES.min}
							max={COPIES.max}
							bind:value={copies}
							disabled={busy}
						/>
					{/if}
				</div>
				{#if !buying && receivedPart}
					<div class="part-note">
						<Callout tone="info" title={t.partReceived(receivedPart.name)}>
							{partWarranty ?? app.settings.client_part_warranty}
						</Callout>
					</div>
				{/if}
			</div>

			<section class="calculation" aria-label={t.issueCalculation}>
				<div class="sum num">
					<div>
						{repaired ? t.orderTotal : t.diagnosticPrice}
						<strong>{total === null || wrong.length ? '—' : formatMoney(total)}</strong>
					</div>
					<div>{t.alreadyPaid} <strong>{paid === null ? '—' : formatMoney(paid)}</strong></div>
					<div class="to-pay" class:negative={pay !== null && pay < 0}>
						{payLabel} <strong>{pay === null ? '—' : formatMoney(Math.abs(pay))}</strong>
					</div>
				</div>
				{#if wrong.length > 0}
					<p class="wrong">{t.wrongSum(wrong.join(', '))}</p>
				{:else if paid === null}
					{#if paymentError}
						<Callout tone="danger">
							{paymentError}
							{#snippet actions()}
								<Button size="sm" onclick={onretry}>{ru.common.retry}</Button>
							{/snippet}
						</Callout>
					{:else}
						<p class="muted" role="status">{t.payments.loading}</p>
					{/if}
				{:else if repaired && total === null && needs.price}
					<p class="muted">{t.issuePriceHint}</p>
				{:else if repaired && total === null}
					<p class="wrong">{t.noPriceHint}</p>
				{/if}
				{#if buying && balance !== null && balance !== 0}
					<p class="wrong">{t.buyoutBalance}</p>
				{:else if !buying && balance !== null && balance < 0}
					<p class="wrong">
						{#if balance !== pay}{t.toRefund(formatMoney(-balance))}.
						{/if}{t.refundHint}
					</p>
				{/if}
				{#if canCollect}
					<div class="payment">
						{#key paymentField}
							<MoneyInput
								id={IDS.payment}
								label={t.payments.issueAmount}
								disabled={busy}
								bind:value={
									() => amount,
									(value) => {
										enteredPayment = value;
										drop('payment');
									}
								}
								bind:invalid={paymentInvalid}
								error={!paymentInvalid && excess ? t.diagnosticExcess : serverErrors.payment}
							/>
						{/key}
						{#if collecting && !buying}
							<Button onclick={() => setPayment(0)} disabled={busy}
								>{t.payments.withoutPayment}</Button
							>
						{:else if !collecting || amount !== pay}
							<Button onclick={() => setPayment(undefined)} disabled={busy}
								>{t.payments.fullAmount}</Button
							>
						{/if}
					</div>
					{#if collecting}
						<IssuePayment bind:method bind:time disabled={busy} />
						<PaymentPoint
							bind:point
							fallback={order.pickup_point_id ?? order.service_point_id}
							disabled={busy}
						/>
					{/if}
				{/if}
				{#if owes && balance !== null}
					{#if !canCollect}
						<p class="muted">{t.noCashHint}</p>
					{/if}
					{#if waiving && canSettle}
						<Button size="sm" variant="ghost" onclick={resetWaiver} disabled={busy}
							>{t.cancelWaiver}</Button
						>
						<Callout tone="warning"
							>{t.waiverEffect(formatMoney(balance), formatMoney((total ?? 0) - balance))}</Callout
						>
						<Select
							label={t.waiverBasis}
							items={reasons}
							required
							bind:value={basis}
							disabled={busy}
						/>
						<Textarea
							label={t.waiverComment}
							bind:value={comment}
							required={basis === 'other'}
							disabled={busy}
						/>
					{:else}
						<p class="notice due"><CircleAlert size={16} aria-hidden="true" />{t.owes}</p>
						<div class="balance-actions">
							{#if canCollect && collecting}
								<Button
									size="sm"
									variant="ghost"
									onclick={() => setPayment(undefined)}
									disabled={busy}>{t.payments.fullAmount}</Button
								>
							{/if}
							{#if canSettle}
								<Button size="sm" variant="ghost" onclick={() => (waiving = true)} disabled={busy}
									>{ru.settlement.waive}</Button
								>
							{/if}
						</div>
					{/if}
				{:else if balance === 0 && !buying}
					<p class="notice"><CircleCheck size={16} aria-hidden="true" />{t.settled}</p>
				{/if}
			</section>
		</div>
	{/if}
	{#snippet footer()}
		{#if issuedNotice}
			<Button variant="primary" onclick={() => (open = false)}>{ru.common.close}</Button>
		{:else}
			<div class="buttons">
				{#if balance !== null && !buying}
					<div class="summary num" class:debt={owes && !waiving} role="status">
						{#if owes}
							{waiving ? ru.settlement.waiver : t.debtClient}
							<strong>{formatMoney(balance)}</strong>
						{:else if balance < 0}
							{t.refund} <strong>{formatMoney(-balance)}</strong>
						{:else}
							{t.atIssue} <strong>{formatMoney(collecting ? (amount ?? 0) : 0)}</strong>
						{/if}
					</div>
				{/if}
				{#if !display.phone}
					<Button variant="ghost" disabled={busy} onclick={() => (open = false)}
						>{ru.common.cancel}</Button
					>
				{/if}
				{#if buying}
					<Button
						variant="primary"
						aria-label={t.buyoutConfirm}
						aria-keyshortcuts={isMac() ? 'Meta+Enter' : 'Control+Enter'}
						shortcut="Mod+Enter"
						{disabled}
						busy={pending === 'withoutPrint'}
						onclick={() => void issue(false)}>{t.buyoutConfirm}</Button
					>
				{:else}
					<Button busy={pending === 'withoutPrint'} {disabled} onclick={() => void issue(false)}
						>{ru.print.issueWithoutAct}</Button
					>
					<Tooltip text={ru.print.issueShortcut(isMac())}>
						{#snippet children(trigger)}
							<Button
								{...mergeTriggerProps(trigger, { onclick: () => void issue(true) })}
								variant="primary"
								class="issue-print"
								icon={display.phone ? undefined : Printer}
								busy={pending === 'print'}
								{disabled}
								aria-keyshortcuts={isMac() ? 'Meta+Enter' : 'Control+Enter'}
								>{ru.print.issueWithAct}</Button
							>
						{/snippet}
					</Tooltip>
				{/if}
			</div>
		{/if}
	{/snippet}
</Dialog>

<ConfirmDialog
	bind:open={
		() => confirmation !== null,
		(show) => {
			if (!show) confirmation = null;
		}
	}
	tone="primary"
	title={t.debtTitle}
	description={t.debtDescription(order?.id ?? 0, canCollect ? amount : 0)}
	cancelLabel={canCollect ? t.backToPayment : t.backToOrder}
	confirmLabel={t.debtConfirm}
	onconfirm={confirmDebt}
>
	{#snippet details()}
		{#if order && balance !== null}
			<div class="terms num">
				<div>
					{t.client} <strong>{clientName?.trim() || t.clientNumber(order.client_id)}</strong>
				</div>
				<div>
					{t.payments.issueAmount} <strong>{formatMoney(collecting ? (amount ?? 0) : 0)}</strong>
				</div>
				<div>{t.debtClient} <strong class="debt">{formatMoney(balance)}</strong></div>
			</div>
		{/if}
	{/snippet}
</ConfirmDialog>

<style>
	.payment {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: end;
		gap: var(--space-2);
	}
	.balance-actions {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-1);
	}
	.terms {
		display: grid;
		gap: var(--space-2);
		border-block: 1px solid var(--border);
		padding-block: var(--space-3);
		margin-top: var(--space-4);
	}
	.terms div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-4);
		align-items: baseline;
	}
	.terms strong {
		text-align: right;
		overflow-wrap: anywhere;
		max-width: 65%;
	}
	.debt {
		color: var(--warning-text);
	}
	.terms .debt {
		font-size: var(--text-xl);
	}
	.layout,
	.pair,
	.prices {
		display: grid;
		grid-template-columns: minmax(0, 1.16fr) minmax(0, 1fr);
	}
	.issue,
	.calculation,
	.amount,
	.sum,
	.work {
		display: flex;
		flex-direction: column;
		min-width: 0;
		gap: var(--space-4);
	}
	.layout > * {
		padding: var(--space-5);
	}
	.calculation {
		background: var(--surface-2);
		border-inline-start: 1px solid var(--border);
	}
	.pair,
	.prices {
		gap: var(--space-3);
	}
	.single {
		grid-template-columns: minmax(0, 1fr);
	}
	.documents:empty {
		display: none;
	}
	.prices {
		grid-template-columns: minmax(0, 1.08fr) repeat(2, minmax(0, 1fr));
	}
	.work {
		gap: var(--space-1);
	}
	.work-head,
	.caption {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		color: var(--text-2);
		font-size: var(--text-sm);
		font-weight: 500;
	}
	.work-head {
		justify-content: space-between;
		flex-wrap: wrap;
	}
	.required {
		color: var(--danger-text);
	}
	.part-note,
	.previous {
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		user-select: text;
	}
	.amount,
	.sum {
		gap: var(--space-2);
	}
	.sum {
		font-size: var(--text-md);
		color: var(--text-2);
	}
	.sum div {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.sum strong {
		color: var(--text);
		font-weight: 500;
		margin-left: auto;
	}
	.to-pay {
		color: var(--text);
		font-size: var(--text-lg);
		font-weight: 600;
		border-top: 1px solid var(--border-strong);
		margin-top: var(--space-1);
		padding-top: var(--space-2);
	}
	.to-pay strong {
		font-size: var(--text-2xl);
		font-weight: 600;
	}
	.negative,
	.negative strong {
		color: var(--danger-text);
	}
	.payment :global(button) {
		color: var(--accent-text);
		border-color: var(--accent);
	}
	.payment :global(input) {
		font-size: var(--text-lg);
		font-weight: 500;
	}
	.notice,
	.muted,
	.wrong,
	.summary {
		font-size: var(--text-sm);
		color: var(--text-2);
		margin: 0;
	}
	.notice {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.notice :global(svg) {
		flex: none;
		color: var(--success-text);
	}
	.notice.due :global(svg),
	.notice.due,
	.wrong,
	.summary.debt {
		color: var(--warning-text);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
		width: 100%;
		justify-content: flex-end;
	}
	.summary {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		margin-right: auto;
	}
	.summary strong {
		font-size: var(--text-md);
	}
	:global(.mw-dialog.phone):has(.issue) :global(.mw-dialog-desc) {
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	:global([data-width='xs']) .layout,
	:global([data-width='sm']) .layout {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='xs']) .layout > * {
		padding: var(--space-4);
	}
	:global([data-width='xs']) .calculation,
	:global([data-width='sm']) .calculation {
		border-inline-start: 0;
		border-top: 1px solid var(--border);
	}
	:global([data-width='xs']) .prices {
		grid-template-columns: repeat(
			auto-fit,
			minmax(min(100%, calc(var(--sidebar-width) * 0.6)), 1fr)
		);
	}
	:global([data-width='xs']) .base {
		grid-column: 1/-1;
	}
	:global([data-width='xs']) .pair:not(.single) {
		display: flex;
		flex-wrap: wrap;
	}
	:global([data-width='xs']) .pair:not(.single) > :global(*) {
		flex: 1 1 calc(var(--sidebar-width) * 0.59);
	}
	:global([data-width='xs']) .pair:not(.single) > :global(:first-child) {
		flex-basis: calc(var(--sidebar-width) - var(--space-4));
	}
	:global([data-width='xs']) .summary {
		flex-basis: 100%;
		justify-content: space-between;
		flex-wrap: wrap;
	}
	:global([data-width='xs']) .buttons :global(button) {
		flex: 1 0 auto;
		min-height: var(--touch-target);
		padding-inline: var(--space-2);
		font-size: var(--text-sm);
	}
</style>
