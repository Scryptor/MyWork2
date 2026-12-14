<script lang="ts">
	import type { SettlementAction } from '$api/SettlementAction';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { ResolveSettlement } from './payments.svelte.js';

	let {
		orderId,
		kind,
		version,
		decisionId,
		paid,
		gross,
		buyout,
		onresolve,
		onrefresh,
		onclose
	}: {
		orderId: number;
		kind: SettlementAction;
		version: number;
		decisionId: number | null;
		paid: number;
		gross: number;
		buyout: number;
		onresolve: ResolveSettlement;
		onrefresh: () => Promise<void>;
		onclose: () => void;
	} = $props();

	const t = ru.settlement;
	const history = $derived(kind === 'verify_history');
	const cancel = $derived(kind === 'cancel_buyout');
	const limit = $derived(Math.max(0, gross - paid));
	let amount = $state<number | null>(null);
	let invalid = $state(false);
	let reason = $state('');
	let failure = $state('');
	let busy = $state(false);
	const disabled = $derived(
		!reason.trim() || (history && (invalid || amount === null || amount < 0 || amount > limit))
	);

	$effect(() => submitShortcut(() => void submit()));

	async function submit() {
		if (disabled || busy) return;
		busy = true;
		failure = '';
		try {
			await onresolve(version, {
				kind,
				reason: reason.trim(),
				expected_paid: paid,
				expected_decision: decisionId,
				...(history && amount !== null ? { amount } : {})
			});
			onclose();
			await onrefresh();
		} catch (e) {
			if (e instanceof ApiError && e.status === 409) {
				onclose();
				await onrefresh();
				toast.show({ message: t.conflict, tone: 'danger' });
			} else failure = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog
	open
	title={cancel ? t.cancelTitle(orderId) : t.verify(orderId)}
	dismissible={!busy}
	{onclose}
>
	<div class="form">
		{#if cancel}
			<strong class="num">{t.payout} {formatMoney(buyout)}</strong>
			<Callout tone="warning">{t.cancelHint}</Callout>
		{:else if history}
			<Callout tone="info">{t.historyHint}</Callout>
			<MoneyInput
				label={t.amount}
				bind:value={amount}
				bind:invalid
				required
				max={limit}
				hint={t.limit(formatMoney(limit))}
				rangeError={t.limit(formatMoney(limit))}
				disabled={busy}
			/>
			<div>
				<Button
					size="sm"
					disabled={busy}
					onclick={() => {
						amount = 0;
						invalid = false;
					}}>{t.historyPaid}</Button
				>
			</div>
		{:else if kind === 'collectible'}
			<Callout tone="info">{t.collectHint(formatMoney(limit))}</Callout>
		{:else if limit > 0}
			<Callout tone="warning">{t.waiverHint(formatMoney(limit), formatMoney(paid))}</Callout>
		{:else}
			<Callout tone="info">{t.closeHint}</Callout>
		{/if}
		<Textarea label={t.reason} required maxlength={1000} disabled={busy} bind:value={reason} />
		{#if failure}<Callout tone="danger">{failure}</Callout>{/if}
	</div>
	{#snippet footer()}
		<Button disabled={busy} onclick={onclose}>{ru.common.cancel}</Button>
		<Button variant="primary" shortcut="Mod+Enter" {busy} {disabled} onclick={() => void submit()}
			>{t.confirm}</Button
		>
	{/snippet}
</Dialog>

<style>
	.form {
		display: grid;
		gap: var(--space-3);
	}
</style>
