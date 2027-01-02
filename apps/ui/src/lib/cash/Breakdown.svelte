<script lang="ts">
	import type { CashGroup } from '$api/CashGroup';
	import { rowMenu } from '#lib/context-menu/runtime.svelte.js';
	import type { RowContext } from '#lib/context-menu/types.js';
	import { lineText } from '#lib/context-menu/reports.js';
	import { sameValue } from '#lib/orders/merge.js';
	import { formatMoney } from '#lib/format/money.js';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import { operationColumns, tabs, type Tab } from './view.js';
	let {
		tab,
		rows,
		onselect
	}: { tab: Exclude<Tab, 'journal'>; rows: CashGroup[]; onselect: (key: string) => void } =
		$props();
	const opening = $derived(tab === 'by_method' || tab === 'by_point');
	function menu(target: Element, row: CashGroup): RowContext | null {
		const anchor = target.closest('tr');
		if (!anchor) return null;
		const line = lineText(anchor);
		const group = tab;
		return {
			section: 'cashSummary',
			commands: { journal: { run: () => onselect(row.key) } },
			fields: { 'сводка.название': row.label, 'сводка.строка': line },
			valid: () =>
				tab === group &&
				sameValue(
					rows.find((item) => item.key === row.key),
					row
				) &&
				lineText(anchor) === line
		};
	}
</script>

{#if rows.length}
	<div class="scroll">
		<table aria-label={tabs[tab]}>
			<thead>
				<tr
					><th scope="col">{tabs[tab]}</th>
					{#if opening}<th scope="col">На начало</th>{/if}
					{#each operationColumns as [key, label] (key)}<th scope="col">{label}</th>{/each}
					<th scope="col">{opening ? 'На конец' : 'Изменение'}</th>
				</tr>
			</thead>
			<tbody>
				{#each rows as row (row.key)}
					<tr use:rowMenu={(target) => menu(target, row)}>
						<th scope="row"
							><button type="button" onclick={() => onselect(row.key)}>{row.label}</button></th
						>
						{#if opening}<td class="num">{formatMoney(row.totals.opening)}</td>{/if}
						{#each operationColumns as [key] (key)}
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
