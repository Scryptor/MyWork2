<!-- «Выдать» (spec 6.4): what is required is filled in right here, then the sum to pay; Ctrl/⌘+Enter
     issues. The fields the dialog changed are saved first, then the order is issued; then the issue act
     is printed when «Печатать акт выдачи» is on (kept on this computer). -->
<script lang="ts" module>
	/** What the dialog fills in before the order is issued. */
	export interface IssueValues {
		work_done: string;
		/** The master — a user marked «Мастер»; null — not chosen. */
		master_user_id: number | null;
		final_price: number | null;
		discount: number;
		warranty: string;
		payment: number | null;
	}
</script>

<script lang="ts">
	import { untrack } from 'svelte';
	import type { Order } from '$api/Order';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { app } from '#lib/app/context.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import { printSettings } from '#lib/print/settings.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import { masterChoices, masterOf, masterValue, type MasterList } from './masters.js';
	import { isNoWarranty, issueWarranty, remaining } from './view.js';

	let {
		open = $bindable(false),
		order,
		paid,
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
		paymentError?: string | null;
		onretry: () => void | Promise<void>;
		/** `masters` is `null` until read: the chosen master then is not «(отключён)». */
		dictionaries: { masters: MasterList; warranty: string[] };
		defaultWarranty: string;
		/** Saves and issues; throws the server's error, which the dialog shows. */
		onissue: (values: IssueValues) => Promise<void>;
	} = $props();

	const t = ru.order;
	type Key = 'work' | 'master' | 'price' | 'discount' | 'payment' | 'warranty';
	const IDS: Record<Key, string> = {
		work: 'issue-work',
		master: 'issue-master',
		price: 'issue-price',
		discount: 'issue-discount',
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
		payment: 'payment',
		warranty: 'warranty'
	};
	const masterOptions = $derived(
		order ? masterChoices(dictionaries.masters, order.master_user_id, order.master) : []
	);
	const warrantyItems = $derived(dictionaries.warranty.map((value) => ({ value })));

	let work = $state('');
	let master = $state<number | null>(null);
	let price = $state<number | null>(null);
	let discount = $state<number | null>(0);
	let warranty = $state('');
	let takePayment = $state(true);
	let enteredPayment = $state<number | null | undefined>();
	let paymentInvalid = $state(false);
	/** The money fields hold text that is not an amount: nothing is issued until it is fixed. */
	let priceInvalid = $state(false);
	let discountInvalid = $state(false);
	let serverErrors = $state<Partial<Record<Key, string>>>({});
	let failure = $state<string | null>(null);
	let busy = $state(false);

	// Every opening starts from the order as it is now.
	$effect.pre(() => {
		if (!open) return;
		untrack(() => {
			priceInvalid = false;
			discountInvalid = false;
			takePayment = true;
			enteredPayment = undefined;
			paymentInvalid = false;
			serverErrors = {};
			failure = null;
			busy = false;
			if (!order) return;
			work = order.work_done;
			master = order.master_user_id;
			price = order.final_price;
			discount = order.discount;
			warranty = issueWarranty(order, defaultWarranty);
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
		...(discountInvalid ? [t.discount] : [])
	]);
	// A wrong amount leaves the sum unknown.
	const pay = $derived(
		paid !== null && wrong.length === 0
			? remaining({ final_price: price, discount: discount ?? 0 }, paid)
			: null
	);
	const collecting = $derived(pay !== null && pay > 0 && takePayment);
	const amount = $derived(enteredPayment === undefined ? pay : enteredPayment);
	/** What stops the issue, in the order of the fields: an empty required field or a wrong amount. */
	const blocking = $derived<Record<Key, boolean>>({
		work: missing.work,
		master: missing.master,
		price: missing.price || priceInvalid,
		discount: discountInvalid,
		payment: collecting && (paymentInvalid || (amount ?? 0) <= 0),
		warranty: missing.warranty
	});
	const payLine = $derived(`${t.toPay} ${pay === null ? '—' : formatMoney(pay)}`);
	const noWarranty = $derived(order !== null && isNoWarranty(order) && warranty === order.warranty);

	function drop(k: Key) {
		if (serverErrors[k]) serverErrors = { ...serverErrors, [k]: undefined };
	}

	async function issue() {
		if (busy || !order || paid === null) return;
		const first = (Object.keys(blocking) as Key[]).find((k) => blocking[k]);
		if (first !== undefined) {
			document.getElementById(IDS[first])?.focus();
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
				discount: discount ?? 0,
				warranty: warranty.trim(),
				payment: collecting ? amount : null
			});
		} catch (e) {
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
				const k = SERVER_FIELDS[f.field];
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
		if (open) return submitShortcut(() => void issue());
	});
</script>

<Dialog bind:open dismissible={!busy} title={t.issueTitle(order?.id ?? 0)}>
	{#if order}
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
			<div class="pair">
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
				<MoneyInput
					id={IDS.discount}
					label={t.discount}
					nullable={false}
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
						{t.finalPrice}
						{price === null ? '—' : formatMoney(price)} − {t.payments.paid.toLowerCase()}
						{formatMoney(paid)} − {t.discount.toLowerCase()}
						{formatMoney(discount ?? 0)}
					</p>
				{/if}
			</div>
			{#if pay !== null && pay > 0}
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
		</div>
	{/if}
	{#snippet footer()}
		<!-- At the bottom, left of the buttons (spec 6.5); Ctrl/⌘+Enter on it still submits. -->
		<div class="print">
			<Switch
				label={ru.print.onIssue}
				bind:checked={
					() => printSettings.onIssue.act, (v) => printSettings.set({ onIssue: { act: v } })
				}
			/>
		</div>
		<div class="buttons">
			<Button disabled={busy} onclick={() => (open = false)}>{ru.common.cancel}</Button>
			<Button
				variant="primary"
				shortcut="Mod+Enter"
				{busy}
				disabled={paid === null}
				onclick={() => void issue()}>{t.issue}</Button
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
