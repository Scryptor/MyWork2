<script lang="ts">
	import Columns3 from '@lucide/svelte/icons/columns-3';
	import Info from '@lucide/svelte/icons/info';
	import type { StockSourceCell } from '$api/StockSourceCell';
	import type { StockLoadField } from '$api/StockLoadField';
	import { display } from '#lib/design/prefs.svelte.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { columnLabel, fields, labels } from './mapping.js';
	import type { LoadSource } from './source.svelte.js';

	let { source }: { source: LoadSource } = $props();
	const t = ru.stock.load;
	const columns = $derived(source.mapping.columns);
	const header = $derived(source.mapping.header);
	const vertical = $derived(display.narrow || columns.length > 4);
	const examples = $derived(source.table?.rows.slice(+header, +header + 3) ?? []);
	const titles = $derived(
		columns.map((_, i) => {
			const first = header
				? source.table?.rows[0]?.cells.find((c) => c.column === i)?.text
				: undefined;
			return [columnLabel(i), first].filter(Boolean).join(' · ');
		})
	);
	function sample(cell?: StockSourceCell) {
		if (!cell) return '—';
		if (cell.kind === 'formula') return 'Формула';
		if (cell.kind === 'error') return cell.text || 'Ошибка';
		if (cell.kind === 'unsupported') return 'Нет значения';
		return [cell.text, cell.currency].filter(Boolean).join(' ') || '—';
	}
	const items = $derived(
		fields.map((value) => ({ value, label: labels[value], disabled: columns.includes(value) }))
	);
</script>

{#snippet selector(i: number, value: StockLoadField | null)}
	<Select
		ariaLabel={'Столбец ' + titles[i]}
		items={[
			{ value: 'skip' as const, label: t.skip },
			...items.map((item) => (item.value === value ? { ...item, disabled: false } : item))
		]}
		bind:value={() => value ?? 'skip', (v) => source.assign(i, v === 'skip' ? null : v)}
	/>
{/snippet}

<section class="stock-load-section">
	<div class="stock-load-line">
		<h4>
			<Columns3 size={16} aria-hidden="true" />{source.mode === 'paste'
				? 'Столбцы списка'
				: 'Столбцы файла'}
		</h4>
		<Checkbox label="Первая строка — заголовки" bind:checked={() => header, source.setHeader} />
	</div>
	<div class="matrix" class:vertical data-columns>
		{#if vertical}
			{#each columns as field, i (i)}
				<div class="column">
					<div>
						<strong>{titles[i]}</strong>
						{@render selector(i, field)}
					</div>
					<div class="samples">
						{#each examples as row (row.source_row)}
							<div>
								<span class="num">{row.source_row}</span><span
									>{sample(row.cells.find((c) => c.column === i))}</span
								>
							</div>
						{/each}
					</div>
				</div>
			{/each}
		{:else}
			<div
				class="matrix-grid"
				style:grid-template-columns={'var(--space-8) ' +
					(columns.length === 4
						? 'minmax(0, 1.42fr) minmax(0, 1.15fr) repeat(2,minmax(0,.7fr))'
						: 'repeat(' + columns.length + ',minmax(0,1fr))')}
			>
				<span class="heading">№</span>
				{#each titles as title, i (i)}<span class="heading" class:price={columns[i] === 'price'}
						>{title}</span
					>{/each}
				<div class="selector"></div>
				{#each columns as field, i (i)}
					<div class="selector">{@render selector(i, field)}</div>
				{/each}
				{#each examples as row (row.source_row)}
					<span class="num number">{row.source_row}</span>
					{#each columns as field, i (i)}
						<span class:price={field === 'price'} class:ignored={!field}
							>{sample(row.cells.find((c) => c.column === i))}</span
						>
					{/each}
				{/each}
			</div>
		{/if}
	</div>
	<div class="stock-load-line stock-load-muted">
		<span class="stock-load-note"
			><Info size={16} aria-hidden="true" />Количество из прайса не влияет на остатки мастерской.</span
		>
		<span
			>Показано {examples.length} из {source.count}{#if source.table?.empty_rows}
				· пустых {source.table.empty_rows}{/if}</span
		>
	</div>
	{#if source.count > 50000}<p>Разделите список на части до {countLabel(50000, t.rows)}.</p>{/if}
</section>

<style>
	.matrix {
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		overflow: hidden;
	}
	.matrix-grid {
		display: grid;
		align-items: stretch;
	}
	.matrix-grid > * {
		padding: var(--space-2);
		border-top: 1px solid var(--border);
		min-width: 0;
		align-content: center;
	}
	.heading,
	.selector {
		background: var(--surface-2);
	}
	.matrix-grid > .heading {
		border-top: 0;
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--text-2);
	}
	.selector :global(.mw-box.select) {
		padding-inline: var(--space-2);
		gap: var(--space-1);
	}
	.selector :global(.mw-box .val) {
		white-space: normal;
		text-overflow: clip;
	}
	.selector :global(.mw-box) {
		height: auto;
		min-height: var(--control-md);
		padding-block: var(--space-1);
	}
	.price {
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
	.ignored,
	.number,
	.samples .num {
		color: var(--text-3);
	}
	.column {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		padding: var(--space-3);
		gap: var(--space-2);
	}
	.column + .column {
		border-top: 1px solid var(--border);
	}
	.column > div {
		display: grid;
		gap: var(--space-1);
		flex: 1 1 15rem;
		min-width: 0;
	}
	.column > .samples {
		flex: 2 1 16rem;
	}
	.samples > div {
		display: flex;
		gap: var(--space-2);
		align-items: baseline;
	}
	.samples .num {
		min-width: var(--space-6);
	}
	.vertical strong,
	.samples {
		font-size: var(--text-sm);
	}
</style>
