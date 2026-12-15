<script lang="ts" generics="Result">
	import Package from '@lucide/svelte/icons/package';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import Wallet from '@lucide/svelte/icons/wallet';
	import { onMount } from 'svelte';
	import type { OrderListItem } from '$api/OrderListItem';
	import { errorReason } from '#lib/api/client.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { formatMoney } from '#lib/format/money.js';
	import { displayName } from '#lib/format/name.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import type { DeletePreview } from './deletion.js';
	import { deviceOf } from './view.js';

	type Review = {
		rows: ReadonlyMap<number, DeletePreview>;
		confirm: () => Promise<Result>;
	};
	let {
		open = $bindable(),
		items,
		prepare,
		onresult
	}: {
		open: boolean;
		items: readonly (Pick<OrderListItem, 'id' | 'device_type' | 'brand' | 'model' | 'client_id'> & {
			client_name?: string;
		})[];
		prepare: (current: () => boolean) => Promise<Review>;
		onresult: (result: Result) => void;
	} = $props();

	const t = ru.order.deletion;
	let shown = $state.raw<Review | null>(null);
	let failure = $state<string | null>(null);
	let busy = $state(false);
	const single = $derived(items.length === 1 ? items[0] : undefined);
	const multiple = $derived(!single);
	const label = $derived(multiple ? t.bulk(countLabel(items.length, ru.orders.forms)) : t.confirm);

	let mounted = false;
	const current = () => mounted && open;
	onMount(() => {
		mounted = true;
		void prepare(current).then(
			(data) => (shown = data),
			(e) => (failure = errorReason(e))
		);
		return () => {
			mounted = false;
		};
	});

	async function confirm() {
		if (!shown || busy || failure) return;
		busy = true;
		try {
			const result = await shown.confirm();
			if (current()) onresult(result);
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

<Dialog bind:open title={single ? t.title(single.id) : `${label}?`} dismissible={!busy}>
	<div class="body">
		{#if failure}
			<Callout tone="danger">{failure}</Callout>
		{:else if !shown}
			<div role="status">{t.checking}</div>
		{:else}
			<div>{multiple ? t.bulkConsequences : t.consequences}</div>
		{/if}
		{#each items as order (order.id)}
			{@const row = shown?.rows.get(order.id)}
			{@const name = order.client_name
				? displayName(order.client_name)
				: ru.order.clientNumber(order.client_id)}
			<div class="identity">
				{#if multiple}<strong>№ {order.id} · </strong>{/if}{deviceOf(order)} · {name}
			</div>
			{#if row && !failure && (row.paid > 0 || row.parts.length)}
				<Callout tone="warning">
					{#if row.paid > 0}
						<div class="warning">
							<Wallet size={16} aria-hidden="true" />
							<span><strong>{paymentText(row.paid, row.prepayment)}</strong> {t.noRefund}</span>
						</div>
					{/if}
					{#each row.parts as part (part.id)}
						<div class="warning">
							<Package size={16} aria-hidden="true" />
							<span><strong>{t.part(part.name, part.quantity)}</strong> {t.noRestock}</span>
						</div>
					{/each}
				</Callout>
			{/if}
		{/each}
	</div>
	{#snippet footer()}
		<Button disabled={busy} onclick={() => (open = false)}>{ru.common.cancel}</Button>
		<Button variant="danger" icon={Trash2} {busy} disabled={!shown || !!failure} onclick={confirm}>
			{label}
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
