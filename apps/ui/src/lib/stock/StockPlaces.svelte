<!-- «Где лежит» (plan 8.6): the cells a position lies in and the unplaced rest. The actions go through the
     editor of the position: what was typed is saved first, the answer is taken by the editor. -->
<script lang="ts">
	import ArrowRightLeft from '@lucide/svelte/icons/arrow-right-left';
	import MapPin from '@lucide/svelte/icons/map-pin';
	import Pencil from '@lucide/svelte/icons/pencil';
	import type { StockPlace } from '$api/StockPlace';
	import type { StockRack } from '$api/StockRack';
	import { errorMessage } from '#lib/api/client.js';
	import { getStockItem, moveStock, putStock, unplaceStock } from '#lib/api/stock.js';
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Section from '#lib/ui/Section.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { balanceText as b } from './balance-text.js';
	import { stockUnsavedText, type StockEditor } from './editor.svelte.js';
	import PlaceDialog from './PlaceDialog.svelte';
	import { balanceRows, cellOf, pointName } from './places.js';
	import StockBalanceDialog from './StockBalanceDialog.svelte';

	let {
		editor,
		racks,
		canEdit
	}: {
		editor: StockEditor;
		/** The racks; null while they are not known (the block shows no hint then). */
		racks: StockRack[] | null;
		canEdit: boolean;
	} = $props();

	const t = ru.stock.places;
	const item = $derived(editor.item);
	const balances = $derived(balanceRows(item));
	const points = $derived(app.points.filter((p) => !p.archived));
	let putting = $state<number | null>(null);
	let moving = $state<StockPlace | null>(null);
	let dialog = $state<{ transfer: boolean; initialPoint?: number } | null>(null);
	let preparing = $state(false);

	const hasRacks = $derived((racks?.length ?? 0) > 0);

	async function edit(transfer: boolean, initialPoint?: number) {
		if (!canEdit || preparing) return;
		preparing = true;
		try {
			if (await editor.flush()) dialog = { transfer, initialPoint };
			else toast.show({ message: stockUnsavedText(editor), tone: 'danger' });
		} finally {
			preparing = false;
		}
	}

	async function unplace(p: StockPlace) {
		try {
			await editor.run(() => unplaceStock(item.id, cellOf(p)));
		} catch (e) {
			toast.show({ message: t.failed(errorMessage(e)), tone: 'danger' });
		}
	}
</script>

<Section title={t.title} icon={MapPin} region>
	{#each balances as row (row.service_point_id)}
		{@const name = pointName(app.points, row.service_point_id)}
		<div class="balance" role="group" aria-label={name}>
			<div class="heading">
				<strong>{name}</strong>
				<strong class="num">{ru.stock.pieces(row.quantity)}</strong>
				{#if canEdit && (points.some((p) => p.id === row.service_point_id) || row.service_point_id === null)}
					{#if row.quantity === 0}
						<Button
							size="sm"
							variant="ghost"
							disabled={preparing}
							onclick={() => void edit(false, row.service_point_id ?? 0)}>{b.replenish}</Button
						>
					{:else}
						<IconButton
							size="sm"
							variant="ghost"
							icon={Pencil}
							label={b.adjust(name)}
							disabled={preparing}
							onclick={() => void edit(false, row.service_point_id ?? 0)}
						/>
					{/if}
				{/if}
			</div>
			{#if row.restock_threshold !== null}
				<p class="hint">{b.override(row.restock_threshold)}</p>
			{/if}
			<ul>
				{#each item.places.filter((p) => (p.service_point_id ?? null) === row.service_point_id) as p (p.code)}
					<li>
						<span class="num">{t.line(p.code, p.quantity)}</span>
						{#if canEdit}
							<span class="row-actions">
								{#if hasRacks}
									<Button
										size="sm"
										variant="ghost"
										aria-label={t.label(t.move, p.code)}
										onclick={() => (moving = p)}>{t.move}</Button
									>
								{/if}
								<Button
									size="sm"
									variant="ghost"
									aria-label={t.label(t.unplace, p.code)}
									onclick={() => void unplace(p)}>{t.unplace}</Button
								>
							</span>
						{/if}
					</li>
				{/each}
				{#if row.unplaced > 0}
					<li>
						<span class="num">{t.unplaced(row.unplaced)}</span>
						{#if canEdit && hasRacks}
							<Button
								size="sm"
								variant="ghost"
								onclick={() => (putting = row.service_point_id ?? 0)}>{t.put}</Button
							>
						{/if}
					</li>
				{/if}
			</ul>
		</div>
	{/each}
	{#if !item.quantity}<p class="hint">{canEdit && points.length ? b.emptyHint : t.nothing}</p>{/if}
	{#if canEdit && (points.length || balances.some((row) => row.service_point_id))}
		<div class="balance-actions">
			<Button size="sm" disabled={preparing} onclick={() => void edit(false)}>{b.edit}</Button>
			{#if item.quantity > 0}
				<Button size="sm" icon={ArrowRightLeft} disabled={preparing} onclick={() => void edit(true)}
					>{b.move}</Button
				>
			{/if}
		</div>
	{/if}
	{#if racks !== null && !hasRacks}<p class="hint">{t.noRacks}</p>{/if}
</Section>

{#if canEdit && dialog}
	<StockBalanceDialog
		bind:open={() => dialog !== null, (v) => !v && (dialog = null)}
		{editor}
		transfer={dialog.transfer}
		initialPoint={dialog.initialPoint}
	/>
{/if}

{#if canEdit && hasRacks && racks}
	<PlaceDialog
		bind:open={() => putting !== null, (v) => !v && (putting = null)}
		mode="put"
		{racks}
		{item}
		sourcePoint={putting ?? undefined}
		onsubmit={async (_id, ref, quantity, service_point_id) => {
			await editor.run(() => putStock(item.id, { place: ref, quantity, service_point_id }));
		}}
		reload={async (id) => {
			const fresh = await getStockItem(id);
			editor.receive(fresh);
			return fresh;
		}}
	/>
	<PlaceDialog
		bind:open={() => moving !== null, (v) => !v && (moving = null)}
		mode="move"
		{racks}
		{item}
		from={moving ?? undefined}
		onsubmit={async (_id, to, quantity) => {
			const from = moving;
			if (!from) return;
			await editor.run(() => moveStock(item.id, { from: cellOf(from), to, quantity }));
		}}
		reload={async (id) => {
			const fresh = await getStockItem(id);
			editor.receive(fresh);
			return fresh;
		}}
	/>
{/if}

<style>
	.balance {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.balance + .balance {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	.heading,
	.balance-actions {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.heading strong:first-child {
		flex: 1;
		overflow-wrap: anywhere;
	}
	.balance-actions {
		flex-wrap: wrap;
		margin-top: var(--space-1);
	}
	ul {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.row-actions {
		display: inline-flex;
		gap: var(--space-1);
	}
	.hint {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
