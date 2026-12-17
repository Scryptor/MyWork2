<script lang="ts">
	import type { CashGroup } from '$api/CashGroup';
	import { formatMoney } from '#lib/format/money.js';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import { tabs, type Tab } from './view.js';
	let {
		tab,
		rows,
		onselect
	}: { tab: Exclude<Tab, 'journal'>; rows: CashGroup[]; onselect: (key: string) => void } =
		$props();
	const opening = $derived(tab === 'by_method' || tab === 'by_point');
	const operations = [
		['income', 'Приход'],
		['expense', 'Расход'],
		['transfer', 'Перемещения'],
		['adjustment', 'Корректировки']
	] as const;
</script>

{#if rows.length}
	<div class="scroll">
		<table aria-label={tabs[tab]}>
			<thead>
				<tr
					><th scope="col">{tabs[tab]}</th>
					{#if opening}<th scope="col">На начало</th>{/if}
					{#each operations as [key, label] (key)}<th scope="col">{label}</th>{/each}
					<th scope="col">{opening ? 'На конец' : 'Изменение'}</th>
				</tr>
			</thead>
			<tbody>
				{#each rows as row (row.key)}
					<tr>
						<th scope="row"
							><button type="button" onclick={() => onselect(row.key)}>{row.label}</button></th
						>
						{#if opening}<td class="num">{formatMoney(row.totals.opening)}</td>{/if}
						{#each operations as [key] (key)}
							<td class="num" class:muted={!row.totals[key]}>{formatMoney(row.totals[key])}</td>
						{/each}
						<td class="num change" class:negative={row.totals.closing < 0}
							>{formatMoney(row.totals.closing)}</td
						>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
{:else}
	<EmptyState title="За период нет операций" description="Выберите другой период или точку." />
{/if}

<style>
	.scroll {
		overflow: auto;
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
	}
	table {
		width: 100%;
		border-spacing: 0;
		font: inherit;
	}
	td,
	th {
		padding: var(--space-3);
		text-align: right;
		background: var(--surface);
		white-space: nowrap;
	}
	th:first-child {
		text-align: left;
		position: sticky;
		left: 0;
		max-width: var(--sidebar-width);
		white-space: normal;
	}
	tbody tr:hover > * {
		background: var(--surface-2);
	}
	td,
	tbody th {
		border-top: 1px solid var(--border);
	}
	thead th {
		background: var(--surface-2);
		font-weight: 500;
		color: var(--text-2);
	}
	button {
		background: none;
		border: 0;
		padding: 0;
		color: var(--accent-text);
		text-align: left;
		cursor: pointer;
		font: inherit;
		overflow-wrap: anywhere;
	}
	button:hover {
		text-decoration: underline;
	}
	.change {
		font-weight: 600;
	}
	.negative {
		color: var(--danger-text);
	}
	.muted {
		color: var(--text-3);
	}
	:global([data-width='xs']) th:first-child {
		max-width: calc(var(--sidebar-width) * 0.65);
	}
</style>
