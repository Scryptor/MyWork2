<!-- A renamed value that stands in orders: «Переименовать „старое“ в „новое“» with the choice to change the
     orders too. The request can take a moment (hundreds of orders): the button is busy, the window stays. -->
<script lang="ts">
	import { untrack } from 'svelte';
	import type { DictionaryStockPreview } from '$api/DictionaryStockPreview';
	import { countLabel } from '#lib/format/index.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';

	let {
		open = $bindable(false),
		from,
		to,
		/** «в 3 заказах» / «у 2 клиентов»: how many records have the value. */
		where,
		/** A warranty: the orders keep their term, so the change in them is off by default. */
		warranty = false,
		stock = null,
		canEditStock = false,
		onconfirm
	}: {
		open: boolean;
		from: string;
		to: string;
		where: string;
		warranty?: boolean;
		stock?: DictionaryStockPreview | null;
		canEditStock?: boolean;
		/** The text of a mistake, or null when it went through (the dialog closes). */
		onconfirm: (inOrders: boolean, stockToken?: string) => Promise<string | null>;
	} = $props();

	const t = ru.dictionaries;
	let everywhere = $state(true);
	let inStock = $state(false);
	let busy = $state(false);
	let error = $state<string | null>(null);

	$effect(() => {
		if (!open) return;
		untrack(() => {
			everywhere = !!where && !warranty;
			inStock = false;
			error = null;
		});
	});

	async function confirm() {
		if (busy) return;
		busy = true;
		error = null;
		try {
			const token = stock?.token;
			error = await onconfirm(everywhere, canEditStock && inStock ? token : undefined);
			if (token !== stock?.token) inStock = false;
			if (error === null) open = false;
		} finally {
			busy = false;
		}
	}

	$effect(() => {
		if (open) return submitShortcut(() => void confirm());
	});
</script>

<Dialog
	bind:open
	title={t.renameTitle(from, to)}
	description={t.renameDescription}
	size="sm"
	dismissible={!busy}
>
	{#if where}
		<Checkbox bind:checked={everywhere} label={t.renameEverywhere(where)} disabled={busy} />
	{/if}
	{#if stock?.items.length}
		<div class="stock">
			<Checkbox
				bind:checked={inStock}
				label={t.renameEverywhere(t.countIn(countLabel(stock.items.length, t.inStock)))}
				disabled={busy || !canEditStock}
			/>
			{#if !canEditStock}<p class="note">{t.stockReadOnly}</p>{/if}
			<ul aria-label={t.stockPreview}>
				{#each stock.items as item (item.id)}
					<li><span>{ru.stock.article(item.id)}</span>{item.display_name}</li>
				{/each}
			</ul>
		</div>
	{/if}
	{#if warranty}<p class="note">{t.warrantyNote}</p>{/if}
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	{#snippet footer()}
		<Button variant="secondary" disabled={busy} onclick={() => (open = false)}>
			{ru.common.cancel}
		</Button>
		<Button variant="primary" {busy} onclick={() => void confirm()}>{t.rename}</Button>
	{/snippet}
</Dialog>

<style>
	.stock {
		display: grid;
		gap: var(--space-2);
		margin-block: var(--space-2);
	}
	ul {
		max-height: 30dvh;
		overflow: auto;
		padding: 0;
		margin: 0;
		background: var(--surface-2);
		border-radius: var(--radius-md);
	}
	li {
		display: flex;
		gap: var(--space-2);
		padding: var(--space-2);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
	li span {
		color: var(--text-2);
		white-space: nowrap;
	}
	.note {
		margin: var(--space-2) 0 0;
		font-size: var(--text-sm);
		color: var(--text-3);
	}
</style>
