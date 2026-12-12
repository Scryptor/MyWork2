<script lang="ts">
	import { untrack } from 'svelte';
	import type { OrderListItem } from '$api/OrderListItem';
	import type { IssueRequest } from '$api/IssueRequest';
	import type { PaymentMethod } from '$api/PaymentMethod';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatTime, paymentTime } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import PaymentFields from '#lib/ui/PaymentFields.svelte';
	import { remaining } from './view.js';

	let {
		open = $bindable(false),
		status,
		items,
		canCash,
		isIssued = () => false,
		onchoose
	}: {
		open: boolean;
		status: string;
		items: readonly OrderListItem[];
		canCash: boolean;
		isIssued?: (statusId: number) => boolean;
		onchoose: (stamp: boolean, requests?: ReadonlyMap<number, IssueRequest>) => void;
	} = $props();

	type Row = {
		order: OrderListItem;
		issued: boolean;
		due: number | null;
		amount: number | null;
		method: PaymentMethod;
		time: string;
		invalid: boolean;
	};

	const t = ru.bulk;
	let rows = $state<Row[]>([]);
	$effect.pre(() => {
		if (!open) return;
		untrack(() => {
			const time = formatTime(serverClock.now());
			rows = items.map((order) => ({
				order,
				issued: isIssued(order.status_id),
				due: remaining(order, order.paid),
				amount: null,
				method: 'cash',
				time,
				invalid: false
			}));
		});
	});

	const active = $derived(rows.filter((r) => !r.issued));
	const received = $derived(active.reduce((sum, r) => sum + (r.amount ?? 0), 0));
	const due = $derived(
		active.reduce((sum, r) => sum + Math.max((r.due ?? 0) - (r.amount ?? 0), 0), 0)
	);
	const invalid = $derived(active.some((r) => r.invalid || (r.amount && !paymentTime(r.time))));

	function choose(stamp: boolean) {
		if (!open || invalid) return;
		const requests =
			canCash && active.length
				? new Map<number, IssueRequest>(
						rows.map((r) => [
							r.order.id,
							{
								expected_paid: r.order.paid,
								...(!r.issued && r.amount
									? {
											payment: r.amount,
											payment_method: r.method,
											payment_time: paymentTime(r.time)
										}
									: {})
							}
						])
					)
				: undefined;
		open = false;
		onchoose(stamp, requests);
	}

	$effect(() => {
		if (open) return submitShortcut(() => choose(true));
	});
</script>

<Dialog bind:open title={t.issuedDateTitle} size={canCash ? 'lg' : 'sm'}>
	<p>{t.issuedDateText(status, countLabel(items.length, t.forms))}</p>
	{#if canCash && active.length}
		<p>{t.paidHint}</p>
		{#each rows as row (row.order.id)}
			{@const id = row.order.id}
			<section role="group" aria-label={t.order(id)}>
				<strong>№ {id} · {row.order.client_name}</strong>
				{#if row.issued}
					<p>{t.alreadyIssued}</p>
				{:else}
					<div class="line">
						<MoneyInput
							label={t.payment(id)}
							bind:value={row.amount}
							bind:invalid={row.invalid}
							max={row.due === null ? undefined : Math.max(0, row.due)}
							disabled={row.due !== null && row.due <= 0}
							rangeError={t.paidLimit}
							placeholder="0"
						/>
						{#if row.due !== null && row.due > 0}
							<Button size="sm" onclick={() => (row.amount = row.due)}>{t.takeRest}</Button>
						{/if}
						<p class="num">
							{row.due === null
								? ru.order.payments.noTotal
								: `${ru.order.payments.remaining} ${row.invalid ? '—' : formatMoney(Math.max(0, row.due - (row.amount ?? 0)))}`}
						</p>
					</div>
					{#if row.amount && !row.invalid}
						<PaymentFields bind:method={row.method} bind:time={row.time} />
					{/if}
				{/if}
			</section>
		{/each}
		<div class="totals num" aria-live="polite">
			<strong>{t.take} {invalid ? '—' : formatMoney(received)}</strong>
			<strong>{t.stillDue} {invalid ? '—' : formatMoney(due)}</strong>
			{#if active.some((row) => row.due === null)}<p>{t.unknownBalance}</p>{/if}
		</div>
	{/if}
	{#snippet footer()}
		<Button onclick={() => (open = false)}>{ru.common.cancel}</Button>
		<Button disabled={invalid} onclick={() => choose(false)}>{t.noStamp}</Button>
		<Button disabled={invalid} variant="primary" shortcut="Mod+Enter" onclick={() => choose(true)}
			>{t.stampNow}</Button
		>
	{/snippet}
</Dialog>

<style>
	p {
		margin: 0;
		color: var(--text-2);
	}
	p + p {
		margin-top: var(--space-2);
	}
	section {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
		overflow-wrap: anywhere;
	}
	.line,
	.totals {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: end;
	}
	.totals {
		justify-content: space-between;
		padding-top: var(--space-3);
	}
	.line p {
		margin-left: auto;
	}
</style>
