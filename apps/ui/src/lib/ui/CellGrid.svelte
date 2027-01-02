<!-- The cells of a rack (plan 8.6): shelves from the top down, cells from left to right. A cell is a button
     with its code and what is in it; the occupied one differs from the empty not by colour alone (a solid
     border and the number against a dashed one), the found one has a magnifier. -->
<script lang="ts">
	import type { StockCell } from '$api/StockCell';
	import Search from '@lucide/svelte/icons/search';
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import type { RowContext } from '#lib/context-menu/types.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';

	let {
		cells,
		shelves,
		perShelf,
		selected = null,
		onselect,
		contextMenu,
		label
	}: {
		cells: StockCell[];
		shelves: number;
		perShelf: number;
		/** The code of the pressed cell. */
		selected?: string | null;
		onselect?: (code: string) => void;
		contextMenu?: (cell: StockCell) => RowContext;
		/** The name of the group for assistive technology. */
		label: string;
	} = $props();

	function cellContext(target: Element): RowContext | null {
		if (!contextMenu) return null;
		const anchor = target.closest<HTMLElement>('[data-cell]');
		const cell = anchor && cells.find((c) => c.code === anchor.dataset.cell);
		if (!anchor || !cell) return null;
		const menu = contextMenu(cell);
		return {
			...menu,
			anchor,
			valid: () => anchor.isConnected && cells.includes(cell) && menu.valid?.() !== false
		};
	}

	function name(c: StockCell) {
		const labels = [];
		if (c.positions > 0) labels.push(countLabel(c.positions, ru.stock.forms));
		if (c.buyouts?.length) labels.push(ru.settlement.buyout);
		return `${c.code}, ${labels.join(', ') || ru.stock.map.cellNothing}`;
	}
</script>

<div
	class="viewport"
	role="group"
	aria-label={label}
	data-shelves={shelves}
	style:--per-shelf={perShelf}
>
	<div class="grid" use:rowMenu={cellContext}>
		{#each cells as c (c.code)}
			<button
				type="button"
				class="cell"
				class:occupied={c.positions > 0 || !!c.buyouts?.length}
				class:found={c.found}
				aria-label={name(c)}
				aria-pressed={selected === c.code}
				data-cell={c.code}
				data-found={c.found ? '' : undefined}
				onclick={() => onselect?.(c.code)}
			>
				<span class="code">{c.code}</span>
				<span class="meta">
					<span class="marker"
						>{#if c.found}<Search size={14} aria-hidden="true" />{/if}</span
					>
					{#if c.buyouts?.length}<span>{ru.settlement.buyout}</span>{/if}
					{#if c.positions > 0}<span class="num">{c.positions}</span>{/if}
				</span>
			</button>
		{/each}
	</div>
</div>

<style>
	.viewport {
		overflow-x: auto;
	}
	.grid {
		display: grid;
		min-width: max-content;
		grid-template-columns: repeat(var(--per-shelf), 1fr);
		gap: var(--space-1-5);
		padding: var(--space-1);
	}
	.cell {
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		gap: var(--space-0-5);
		min-width: var(--control-lg);
		min-height: var(--space-12);
		padding: var(--space-1) var(--space-1-5);
		border: 1px dashed var(--border);
		border-radius: var(--radius-md);
		background: transparent;
		color: var(--text-3);
		font: inherit;
		font-size: var(--text-sm);
		text-align: left;
		cursor: pointer;
	}
	.cell:hover {
		background: var(--surface-2);
	}
	.cell.occupied {
		border: 1px solid var(--border-strong);
		background: var(--surface-2);
		color: var(--text);
	}
	.cell.found {
		border-color: var(--accent);
		outline: 1px solid var(--accent);
		outline-offset: -2px;
	}
	.cell[aria-pressed='true'] {
		background: var(--accent-soft);
		color: var(--accent-text);
		outline: 2px solid var(--accent);
		outline-offset: 1px;
	}
	.code {
		white-space: nowrap;
	}
	.meta {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-1);
		min-height: var(--space-4);
		color: var(--accent-text);
		font-weight: 600;
	}
	.marker {
		display: grid;
		place-items: center;
		width: var(--space-4);
		height: var(--space-4);
	}
	.cell.occupied .meta .num {
		color: var(--text);
	}
</style>
