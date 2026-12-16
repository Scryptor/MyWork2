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
	export type IssueValues = Pick<IssueRequest, 'payment_method' | 'payment_time'> & {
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
	import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import { tick, untrack } from 'svelte';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import PaymentFields from '#lib/ui/PaymentFields.svelte';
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
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import {
		orderMasterChoices,
		masterName,
		masterOf,
		masterValue,
		type MasterList
	} from './masters.js';
	import { mergeRemote, sameValue } from './merge.js';
	import { isNoWarranty, issueWarranty, orderTotal } from './view.js';

	let {
		open = $bindable(false),
		order,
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
	let decision = $state<IssueSettlement['kind'] | ''>('');
	type Basis = keyof typeof t.waiverReasons;
	const reasons = (Object.keys(t.waiverReasons) as Basis[]).map((value) => ({
		value,
		label: t.waiverReasons[value]
	}));
	let basis = $state<Basis | null>(null);
	let comment = $state('');
	function resetDecision() {
		decision = '';
		basis = null;
		comment = '';
	}
	function chooseOutcome(next: Outcome | null) {
		if (!next || next === outcome) return;
		outcome = next;
		resetDecision();
		enteredPayment = undefined;
		paymentInvalid = false;
		serverErrors = {};
		failure = null;
	}
	let work = $state('');
	const typicalWorks = $derived(
		(dictionaries.work_done ?? []).map((value) => ({ value, label: value }))
	);
	function addWork(value: string | null) {
		if (!value) return;
		work = work.trimEnd();
		work = work ? work + '\n' + value : value;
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
	let takePayment = $state(true);
	let method = $state<PaymentMethod>('cash');
	let time = $state('');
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
		resetDecision();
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
		enteredPayment = undefined;
		paymentInvalid = false;
		work = next.work;
		master = next.master;
		price = next.price;
		discount = next.discount;
		urgency = next.urgency;
		warranty = next.warranty;
	}

	// Every opening starts from the order as it is now.
	$effect.pre(() => {
		if (!open) return;
		untrack(() => {
			outcome = result === 'no_fault' ? 'diagnostics' : 'repaired';
			reason = result === 'no_fault' ? (order?.device?.conclusion ?? '') : '';
			buyoutAmount = null;
			buyoutInvalid = false;
			buyoutReason = '';
			diagnostic = 0;
			diagnosticInvalid = false;
			copies = printSettings.actCopies;
			takePayment = true;
			method = 'cash';
			time = formatTime(serverClock.now());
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
	const collecting = $derived(canCollect && takePayment);
	const amount = $derived(enteredPayment === undefined ? pay : enteredPayment);
	const excess = $derived(!repaired && pay !== null && amount !== null && amount > pay);
	const balance = $derived(
		pay === null || (collecting && paymentInvalid) ? null : pay - (collecting ? (amount ?? 0) : 0)
	);
	const owes = $derived(!buying && balance !== null && balance > 0);
	// Любое изменение расчёта требует заново подтвердить остаток, даже если итог совпал.
	$effect.pre(() => {
		void paid;
		void balance;
		void takePayment;
		resetDecision();
	});
	const settlement = $derived.by<IssueSettlement | undefined>(() => {
		if (!owes) return;
		if (decision === 'collectible') return { kind: 'collectible' };
		if (decision !== 'waived' || !canSettle || !basis || (basis === 'other' && !comment.trim()))
			return;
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
		payment: collecting && (paymentInvalid || (amount ?? 0) <= 0 || excess),
		warranty: missing.warranty
	});
	const disabled = $derived(
		busy ||
			paid === null ||
			(owes && !settlement) ||
			(buying &&
				(!canSettle ||
					buyoutInvalid ||
					(buyoutAmount ?? 0) <= 0 ||
					balance !== 0 ||
					Object.values(blocking).some(Boolean)))
	);
	const payLine = $derived.by(() => {
		if (pay === null) return `${t.toPay} —`;
		if (pay < 0) {
			return repaired
				? `${t.payments.overpaid} ${formatMoney(-pay)}`
				: t.toRefund(formatMoney(-pay));
		}
		return `${t.toPay} ${formatMoney(pay)}`;
	});
	const noWarranty = $derived(order !== null && isNoWarranty(order) && warranty === order.warranty);

	function drop(k: Key) {
		if (k === 'price' || k === 'discount' || k === 'urgency' || k === 'payment') resetDecision();
		if (serverErrors[k]) serverErrors = { ...serverErrors, [k]: undefined };
	}

	async function issue(printAct: boolean) {
		if (disabled || issuedNotice || !order || paid === null) return;
		const first = (Object.keys(blocking) as Key[]).find((k) => blocking[k]);
		if (first !== undefined) {
			document.getElementById(IDS[first])?.focus();
			return;
		}
		if (collecting && !paymentTime(time)) {
			document.getElementById('issue-payment-time')?.focus();
			return;
		}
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
				...(collecting ? { payment_method: method, payment_time: paymentTime(time) } : {}),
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
				resetDecision();
				enteredPayment = undefined;
				paymentInvalid = false;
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

<Dialog bind:open size="lg" dismissible={!busy} title={t.issueTitle(order?.id ?? 0)}>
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
		<div class="issue">
			{#if failure}<Callout tone="danger">{failure}</Callout>{/if}
			{#if result}
				<Callout tone="info">{ru.devices[result]} · {order.device?.conclusion}</Callout>
			{/if}
			<Select
				label={t.issueResult}
				items={outcomes}
				bind:value={() => outcome, chooseOutcome}
				disabled={busy}
			/>
			{#if outcome !== 'repaired'}
				{#if buying}
					<MoneyInput
						label={t.buyoutAmount}
						bind:value={buyoutAmount}
						bind:invalid={buyoutInvalid}
						required
						disabled={busy}
						hint={t.buyoutHint}
						error={!buyoutInvalid && (buyoutAmount ?? 0) <= 0 ? t.buyoutPositive : undefined}
					/>
				{/if}
				<Textarea
					id={IDS.work}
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
					error={missing.work ? t.required : serverErrors.work}
					hint={buying ? undefined : t.withoutRepairHint}
				/>
				{#if !buying && order.work_done.trim()}
					<details class="muted">
						<summary>{t.replacedWork}</summary>
						<div class="previous">{order.work_done}</div>
					</details>
				{/if}
			{:else}
				<Textarea
					id={IDS.work}
					label={t.workDone}
					focusShortcut={workspaceKeys.value.workDone}
					required={needs.work}
					bind:value={
						() => work,
						(v) => {
							work = v;
							drop('work');
						}
					}
					error={previousNoRepair
						? t.checkPreviousResult
						: missing.work
							? t.required
							: serverErrors.work}
				/>
				{@render previous('work')}
				{#if typicalWorks.length > 0}
					<Select
						label={t.typicalWork}
						placeholder={t.addWork}
						items={typicalWorks}
						bind:value={() => null, addWork}
						disabled={busy}
					/>
				{/if}
			{/if}
			<Select
				id={IDS.master}
				label={t.master}
				required={needs.master}
				items={masterOptions.items}
				disabled={masterOptions.disabled}
				bind:value={
					() => masterValue(master),
					(v) => {
						master = masterOf(v);
						drop('master');
					}
				}
				error={missing.master
					? masterOptions.disabled
						? t.masterRequiredLocked
						: t.required
					: serverErrors.master}
			/>
			{@render previous('master')}
			{#if repaired}
				<MoneyInput
					id={IDS.price}
					disabled={free}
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
					error={missing.price && !priceInvalid ? t.required : serverErrors.price}
				/>
				{@render previous('price')}
				<div class="pair">
					<div class="amount">
						<AdjustmentInput
							id={IDS.discount}
							disabled={free}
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
							disabled={free}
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
					disabled={free}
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
					error={missing.price && !diagnosticInvalid ? t.required : serverErrors.price}
				/>
			{/if}
			<div class="sum num">
				<p class="to-pay" class:negative={pay !== null && pay < 0}>{payLine}</p>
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
				{:else if !repaired}
					<p class="muted">
						{t.diagnosticBreakdown(
							diagnostic === null ? '—' : formatMoney(diagnostic),
							formatMoney(paid)
						)}
					</p>
				{:else}
					<p class="muted">
						{t.issueBreakdown(total === null ? '—' : formatMoney(total), formatMoney(paid))}
					</p>
					{#if total === null}<p class="wrong">{t.noPriceHint}</p>{/if}
				{/if}
				{#if buying && balance !== null && balance !== 0}
					<p class="wrong">{t.buyoutBalance}</p>
				{:else if !buying && balance !== null && balance < 0}
					<p class="wrong">
						{#if balance !== pay}{t.toRefund(formatMoney(-balance))}.
						{/if}{t.refundHint}
					</p>
				{/if}
			</div>
			{#if canCollect}
				<div class="pair">
					<Switch label={t.payments.takeAtIssue} bind:checked={takePayment} disabled={busy} />
					<MoneyInput
						id={IDS.payment}
						label={t.payments.issueAmount}
						disabled={!takePayment || busy}
						bind:value={
							() => amount,
							(value) => {
								enteredPayment = value;
								drop('payment');
							}
						}
						bind:invalid={paymentInvalid}
						error={takePayment
							? excess
								? t.diagnosticExcess
								: blocking.payment
									? t.payments.issuePositive
									: serverErrors.payment
							: undefined}
					/>
				</div>
				{#if collecting}
					<PaymentFields id="issue-payment-time" bind:method bind:time disabled={busy} />
				{/if}
			{/if}
			{#if owes && balance !== null}
				<SegmentedControl
					label={t.decision}
					bind:value={decision}
					options={[
						{ value: 'collectible', label: t.leaveDebt(formatMoney(balance)) },
						...(canSettle ? [{ value: 'waived' as const, label: t.waive }] : [])
					]}
					hint={canSettle ? undefined : t.noCashHint}
					disabled={busy}
				/>
				{#if decision === 'waived' && canSettle}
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
				{/if}
			{/if}
			{#if repaired}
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
					error={missing.warranty ? t.required : serverErrors.warranty}
				/>
				{@render previous('warranty')}
			{/if}
			{#if !buying && receivedPart}
				<div class="part-note">
					<Callout tone="info" title={t.partReceived(receivedPart.name)}>
						{partWarranty ?? app.settings.client_part_warranty}
					</Callout>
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
	{/if}
	{#snippet footer()}
		{#if issuedNotice}
			<Button variant="primary" onclick={() => (open = false)}>{ru.common.close}</Button>
		{:else}
			<div class="buttons">
				{#if !app.me.open_mode}<span class="issuer muted">{t.issuing(app.me.name)}</span>{/if}
				<Button disabled={busy} onclick={() => (open = false)}>{ru.common.cancel}</Button>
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

<style>
	.buttons {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-2);
		width: 100%;
	}
	.part-note {
		white-space: pre-line;
		overflow-wrap: anywhere;
	}
	.issuer {
		margin-right: auto;
		overflow-wrap: anywhere;
	}
	:global([data-width='xs']) .issuer {
		flex-basis: 100%;
	}
	:global([data-width='xs']) .buttons :global(button) {
		flex: 1 0 auto;
	}
	:global([data-width='xs']) .buttons :global(.issue-print) {
		flex-basis: 100%;
	}
	.issue {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.pair {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-3);
	}
	.amount {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.previous {
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		user-select: text;
	}
	.sum {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		padding: var(--space-3) var(--space-4);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.sum p {
		margin: 0;
	}
	.to-pay {
		font-size: var(--text-xl);
		font-weight: 600;
	}
	.to-pay.negative {
		color: var(--danger-text);
	}
	.muted {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.wrong {
		color: var(--warning-text);
		font-size: var(--text-sm);
	}
	:global([data-width='xs']) .pair {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
