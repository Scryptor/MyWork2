<!-- «Выдать» (spec 6.4): what is required is filled in right here, then the sum to pay; Ctrl/⌘+Enter
     issues. The fields the dialog changed are saved first, then the order is issued; then the issue act
     is printed when «Печатать акт выдачи» is on (kept on this computer). -->
<script lang="ts" module>
	import type { PaymentMethod } from '$api/PaymentMethod';
	import type { IssueRequest } from '$api/IssueRequest';
	import type { PriceAdjustment } from '$api/PriceAdjustment';
	/** What the dialog fills in before the order is issued. */
	export interface IssueValues extends Pick<IssueRequest, 'payment_method' | 'payment_time'> {
		work_done: string;
		/** The master — a user marked «Мастер»; null — not chosen. */
		master_user_id: number | null;
		final_price: number | null;
		discount_rule: PriceAdjustment;
		urgency_rule: PriceAdjustment;
		skipPrint?: boolean;
		warranty: string;
		payment: number | null;
		copies?: number;
	}
</script>

<script lang="ts">
	import { tick, untrack } from 'svelte';
	import type { Order } from '$api/Order';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import PaymentFields from '#lib/ui/PaymentFields.svelte';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { formatTime, paymentTime } from '#lib/format/date.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatMoney, adjustmentAmount, adjustmentText } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import { canPrintDirectly } from '#lib/print/platform.js';
	import { COPIES, printSettings } from '#lib/print/settings.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import AdjustmentInput from '#lib/ui/AdjustmentInput.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import { masterChoices, masterName, masterOf, masterValue, type MasterList } from './masters.js';
	import { mergeRemote, sameValue } from './merge.js';
	import { isNoWarranty, issueWarranty, remaining } from './view.js';

	let {
		open = $bindable(false),
		order,
		paid,
		issuedNotice = null,
		paymentError = null,
		onretry,
		dictionaries,
		defaultWarranty,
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
		order ? masterChoices(dictionaries.masters, order.master_user_id, order.master) : []
	);
	const warrantyItems = $derived(dictionaries.warranty.map((value) => ({ value })));

	let copies = $state(1);
	let skipPrint = $state(false);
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
	const discountSum = $derived(adjustmentAmount(discount, price));
	const urgencySum = $derived(adjustmentAmount(urgency, price));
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
	let busy = $state(false);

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
		price: t.issuePrice,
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
			copies = printSettings.actCopies;
			skipPrint = false;
			takePayment = true;
			method = 'cash';
			time = formatTime(serverClock.now());
			serverErrors = {};
			failure = null;
			busy = false;
			readOrder();
		});
	});

	/** «Обязательно при выдаче» (spec 6.8): the settings give the whole set of what is required. */
	const needs = $derived({
		work: app.settings.issue_required.includes('work_done'),
		master: app.settings.issue_required.includes('master'),
		price: app.settings.issue_required.includes('final_price'),
		warranty: app.settings.issue_required.includes('warranty')
	});
	const missing = $derived({
		work: needs.work && work.trim() === '',
		master: needs.master && master === null,
		price: needs.price && price === null,
		warranty: needs.warranty && warranty.trim() === ''
	});
	const wrong = $derived([
		...(priceInvalid ? [t.issuePrice] : []),
		...(discountInvalid ? [t.discount] : []),
		...(urgencyInvalid ? [t.urgency] : [])
	]);
	// A wrong amount leaves the sum unknown.
	const pay = $derived(
		paid !== null && wrong.length === 0
			? remaining({ final_price: price, discount: discountSum, urgency_fee: urgencySum }, paid)
			: null
	);
	const canCollect = $derived(app.can('cash') && pay !== null && pay > 0);
	const collecting = $derived(canCollect && takePayment);
	const amount = $derived(enteredPayment === undefined ? pay : enteredPayment);
	/** What stops the issue, in the order of the fields: an empty required field or a wrong amount. */
	const blocking = $derived<Record<Key, boolean>>({
		work: missing.work,
		master: missing.master,
		price: missing.price || priceInvalid,
		discount: discountInvalid,
		urgency: urgencyInvalid,
		payment: collecting && (paymentInvalid || (amount ?? 0) <= 0),
		warranty: missing.warranty
	});
	const payLine = $derived(`${t.toPay} ${pay === null ? '—' : formatMoney(pay)}`);
	const noWarranty = $derived(order !== null && isNoWarranty(order) && warranty === order.warranty);

	function drop(k: Key) {
		if (serverErrors[k]) serverErrors = { ...serverErrors, [k]: undefined };
	}

	async function issue() {
		if (busy || issuedNotice || !order || paid === null) return;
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
		busy = true;
		serverErrors = {};
		failure = null;
		try {
			await onissue({
				work_done: work.trim(),
				master_user_id: master,
				final_price: price,
				discount_rule: discount,
				urgency_rule: urgency,
				...(skipPrint ? { skipPrint } : {}),
				warranty: warranty.trim(),
				payment: collecting ? amount : null,
				...(collecting ? { payment_method: method, payment_time: paymentTime(time) } : {}),
				...(printSettings.onIssue.act && !skipPrint && canPrintDirectly() ? { copies } : {})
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
			else failure = errorMessage(e);
		} finally {
			busy = false;
		}
	}

	$effect(() => {
		if (open && !issuedNotice) return submitShortcut(() => void issue());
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
			<Textarea
				id={IDS.work}
				label={t.workDone}
				required={needs.work}
				bind:value={
					() => work,
					(v) => {
						work = v;
						drop('work');
					}
				}
				error={missing.work ? t.required : serverErrors.work}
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
			<Select
				id={IDS.master}
				label={t.master}
				required={needs.master}
				items={masterOptions}
				bind:value={
					() => masterValue(master),
					(v) => {
						master = masterOf(v);
						drop('master');
					}
				}
				error={missing.master ? t.required : serverErrors.master}
			/>
			{@render previous('master')}
			<MoneyInput
				id={IDS.price}
				label={t.issuePrice}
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
						label={t.discount}
						{price}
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
						label={t.urgency}
						{price}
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
				{:else}
					<p class="muted">
						{t.issueBreakdown(
							price === null ? '—' : formatMoney(price),
							urgencySum ? formatMoney(urgencySum) : '',
							formatMoney(paid),
							formatMoney(discountSum)
						)}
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
							? blocking.payment
								? t.payments.issuePositive
								: serverErrors.payment
							: undefined}
					/>
				</div>
				{#if collecting}
					<PaymentFields id="issue-payment-time" bind:method bind:time disabled={busy} />
				{/if}
			{/if}
			<Combobox
				id={IDS.warranty}
				label={t.warranty}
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
			{#if printSettings.onIssue.act && !skipPrint && canPrintDirectly()}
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
			<!-- At the bottom, left of the buttons (spec 6.5); Ctrl/⌘+Enter on it still submits. -->
			<div class="print">
				<Switch
					label={ru.print.onIssue}
					disabled={busy || skipPrint}
					help={ru.print.onIssueHelp}
					bind:checked={
						() => printSettings.onIssue.act && !skipPrint,
						(v) => printSettings.set({ onIssue: { act: v } })
					}
				/>
				{#if printSettings.onIssue.act}
					<Switch label={ru.print.skipOnce} bind:checked={skipPrint} disabled={busy} />
				{/if}
			</div>
			<div class="buttons">
				<Button disabled={busy} onclick={() => (open = false)}>{ru.common.cancel}</Button>
				<Button
					variant="primary"
					shortcut="Mod+Enter"
					{busy}
					disabled={paid === null}
					onclick={() => void issue()}>{skipPrint ? ru.print.issueWithoutAct : t.issue}</Button
				>
			</div>
		{/if}
	{/snippet}
</Dialog>

<style>
	/* The switch on the left, the buttons on the right; a narrow footer puts the buttons, together, on a
	   line of their own. */
	.print {
		display: flex;
		flex-direction: column;
		margin-inline-end: auto;
	}
	.buttons {
		align-self: flex-start;
		display: flex;
		gap: var(--space-2);
		margin-inline-start: auto;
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
