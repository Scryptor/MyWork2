<script lang="ts">
	import Package from '@lucide/svelte/icons/package';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import Wallet from '@lucide/svelte/icons/wallet';
	import { onMount } from 'svelte';
	import type { Client } from '$api/Client';
	import { errorReason } from '#lib/api/client.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { formatMoney } from '#lib/format/money.js';
	import { displayName } from '#lib/format/name.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import type { OrderActions } from './actions.svelte.js';
	import type { OrderPartsState } from './parts.svelte.js';
	import { deviceOf } from './view.js';

	let {
		actions,
		parts,
		client,
		ondeleted
	}: {
		actions: OrderActions;
		parts: OrderPartsState;
		client: Client | null;
		ondeleted: () => void;
	} = $props();

	const t = ru.order.deletion;
	let shown = $state.raw<Awaited<ReturnType<OrderActions['prepareDelete']>> | null>(null);
	let failure = $state<string | null>(null);
	let busy = $state(false);
	const order = $derived(actions.editor!.order);
	const name = $derived(
		client ? displayName(client.full_name) : ru.order.clientNumber(order.client_id)
	);

	onMount(() => {
		void actions.prepareDelete(parts).then(
			(data) => (shown = data),
			(e) => (failure = errorReason(e))
		);
	});

	async function confirm() {
		if (!shown || busy || failure) return;
		busy = true;
		try {
			if (await shown.confirm()) ondeleted();
		} catch (e) {
			failure = isConflict(e) ? t.changed : errorReason(e);
		} finally {
			busy = false;
		}
	}

	function paymentText(paid: number, prepayment: number) {
		if (paid === prepayment) return t.prepayment(formatMoney(paid));
		if (prepayment > 0) return t.withPrepayment(formatMoney(paid), formatMoney(prepayment));
		return t.paid(formatMoney(paid));
	}
</script>

<Dialog bind:open={actions.deleteOpen} title={t.title(order.id)} dismissible={!busy}>
	<div class="body">
		<div class="identity">{deviceOf(order)} · {name}</div>
		{#if failure}
			<Callout tone="danger">{failure}</Callout>
		{:else if !shown}
			<div role="status">{t.checking}</div>
		{:else}
			<div>{t.consequences}</div>
			{#if shown.paid > 0 || shown.parts.length}
				<Callout tone="warning">
					{#if shown.paid > 0}
						<div class="warning">
							<Wallet size={16} aria-hidden="true" />
							<span><strong>{paymentText(shown.paid, shown.prepayment)}</strong> {t.noRefund}</span>
						</div>
					{/if}
					{#each shown.parts as part (part.id)}
						<div class="warning">
							<Package size={16} aria-hidden="true" />
							<span><strong>{t.part(part.name, part.quantity)}</strong> {t.noRestock}</span>
						</div>
					{/each}
				</Callout>
			{/if}
		{/if}
	</div>
	{#snippet footer()}
		<Button disabled={busy} onclick={() => (actions.deleteOpen = false)}>{ru.common.cancel}</Button>
		<Button variant="danger" icon={Trash2} {busy} disabled={!shown || !!failure} onclick={confirm}>
			{t.confirm}
		</Button>
	{/snippet}
</Dialog>

<style>
	.body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	.identity {
		color: var(--text-2);
	}
	.warning {
		display: flex;
		gap: var(--space-2);
	}
	.warning + .warning {
		margin-top: var(--space-2);
	}
	.warning :global(svg) {
		flex: none;
		margin-top: var(--space-0-5);
	}
	strong {
		font-weight: 600;
	}
</style>
