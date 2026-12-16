<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import { ru } from '#lib/i18n/ru.js';
	import { createStockList, type StockList } from '#lib/stock/list.svelte.js';
	import { matchingDevices } from '#lib/stock/compatibility.js';
	import { placeCodes } from '#lib/stock/places.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';

	let { brand, model }: { brand: string; model: string } = $props();
	const t = ru.intake;
	let expanded = $state(true);
	let list = $state.raw<StockList | null>(null);
	let retry = $state(0);

	$effect(() => {
		const device = { brand: brand.trim() || undefined, model: model.trim() };
		void retry;
		list = null;
		expanded = true;
		if (!device.model) return;
		const next = createStockList();
		const timer = setTimeout(() => {
			next.load({ ...device, sort: 'quantity', descending: true });
			list = next;
		}, 300);
		return () => {
			clearTimeout(timer);
			next.dispose();
		};
	});
</script>

{#if list && (list.rows.length || !list.loading)}
	{#if list.error && !list.rows.length}
		<div class="hint">
			{t.compatibleFailed}
			<Button size="sm" onclick={() => retry++}>{ru.common.retry}</Button>
		</div>
	{:else if !list.total}
		<div class="hint">{t.noCompatible}</div>
	{:else}
		<div class="parts">
			<Button
				size="sm"
				variant="ghost"
				aria-expanded={expanded}
				icon={expanded ? ChevronUp : ChevronDown}
				onclick={() => (expanded = !expanded)}>{t.compatible} · {list.total}</Button
			>
			{#if expanded}
				<ul aria-label={t.compatible}>
					{#each list.rows as item (item.id)}
						{@const match = matchingDevices(item, brand, model)}
						<li>
							<span
								>{item.display_name}{#if match}
									· {match}{/if}</span
							>
							<span class="num">{ru.stock.pieces(item.quantity)}</span>
							<span class="hint">
								{placeCodes(item.places)}
								{#if item.needs_restock}<Badge tone="warning">{ru.stock.restock}</Badge>{/if}
							</span>
						</li>
					{/each}
				</ul>
				{#if list.rows.length < list.total}
					<Button size="sm" busy={list.loading} onclick={() => list?.loadMore()}
						>{list.error ? ru.common.retry : ru.stock.historyMore}</Button
					>
				{/if}
			{/if}
		</div>
	{/if}
{/if}

<style>
	.parts {
		padding: var(--space-1);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0 var(--space-2);
		max-height: calc(3 * var(--space-12));
		overflow-y: auto;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 2fr) auto minmax(0, 1fr);
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-1-5) 0;
		border-top: 1px solid var(--border);
		font-size: var(--text-md);
		overflow-wrap: anywhere;
	}
	.hint {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	:global([data-width='xs']) li {
		grid-template-columns: minmax(0, 1fr) auto;
	}
	:global([data-width='xs']) li .hint {
		grid-column: 1 / -1;
	}
	li .hint:empty {
		display: none;
	}
</style>
