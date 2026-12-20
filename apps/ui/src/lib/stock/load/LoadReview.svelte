<script lang="ts">
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import FileSpreadsheet from '@lucide/svelte/icons/file-spreadsheet';
	import Info from '@lucide/svelte/icons/info';
	import Search from '@lucide/svelte/icons/search';
	import { tick } from 'svelte';
	import type { StockCategory } from '$api/StockCategory';
	import { app } from '#lib/app/context.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { categoryPath } from '../categories.js';
	import { pointName } from '../places.js';
	import LoadRow from './LoadRow.svelte';
	import type { LoadTarget } from './decisions.js';
	import type { LoadReview, ReviewFilter } from './review.svelte.js';
	import type { LoadSource } from './source.svelte.js';

	let {
		review,
		source,
		categories,
		onshowdeleted
	}: {
		review: LoadReview;
		source: LoadSource;
		categories: StockCategory[];
		onshowdeleted?: (id: number) => void;
	} = $props();
	const t = ru.stock.load;
	const filters = $derived<{ value: ReviewFilter; label: string; count: number }[]>([
		{ value: 'all', label: 'Все', count: review.total },
		{ value: 'selected', label: 'К записи', count: review.summary.selected },
		{ value: 'skipped', label: 'Пропуск', count: review.total - review.summary.selected }
	]);
	let expanded = $state<number | null>(null);
	let container = $state<HTMLDivElement>();
	const description = $derived(
		[
			source.mode === 'paste' ? 'Список' : source.file?.name,
			source.catalog ? source.supplier.trim() || ru.stock.catalog.noSupplier : '',
			source.sheetName
		]
			.filter(Boolean)
			.join(' · ')
	);
	const targets = $derived<LoadTarget[]>([
		...(source.catalog ? ['offer' as const] : []),
		...(source.stock ? ['stock' as const] : [])
	]);

	async function jumpTo(row: number) {
		review.jumpTo(row);
		expanded = row;
		await tick();
		const node = container?.querySelector<HTMLElement>('[data-source-row="' + row + '"]');
		const target =
			node?.querySelector<HTMLElement>('[data-problem]') ??
			node?.querySelector<HTMLElement>('[aria-expanded]');
		target?.focus();
		target?.scrollIntoView({ block: 'nearest' });
	}
	async function page(next: number) {
		review.page = next;
		expanded = null;
		await tick();
		container?.focus();
		container?.scrollIntoView({ block: 'start' });
	}
</script>

{#snippet paginator()}
	<div class="pages">
		<Button
			size="sm"
			aria-label="Предыдущая страница"
			icon={ChevronLeft}
			disabled={review.page === 0}
			onclick={() => page(review.page - 1)}
		/>
		<span class="num">Страница {review.page + 1} из {review.lastPage + 1}</span>
		<Button
			size="sm"
			aria-label="Следующая страница"
			icon={ChevronRight}
			disabled={review.page === review.lastPage}
			onclick={() => page(review.page + 1)}
		/>
	</div>
{/snippet}

{#snippet bulk(target: LoadTarget)}
	{@const marks = review.bulk(target)}
	{@const name = target === 'offer' ? ru.stock.catalog.open : ru.stock.title}
	<Checkbox
		label={name + ' · ' + marks.count}
		disabled={!marks.count}
		indeterminate={marks.indeterminate}
		bind:checked={() => marks.checked, (v) => review.selectFiltered(target, v)}
	/>
{/snippet}

<div class="stock-load-line">
	<strong class="stock-load-note"
		><FileSpreadsheet size={16} aria-hidden="true" />{description}</strong
	>
	{#if source.stock && app.can('stock_create')}
		<div class="stock-load-muted">
			Точка <strong
				>{source.point ? pointName(app.points, source.point) : ru.stock.map.noPoint}</strong
			>
			· Категория <strong>{categoryPath(categories, source.category)}</strong>
		</div>
	{/if}
</div>
<div class="stock-load-line tools">
	<div class="filters">
		{#each filters as filter (filter.value)}
			<Button
				size="sm"
				aria-pressed={review.filter === filter.value}
				onclick={() => (review.filter = filter.value)}
				>{filter.label} <span class="num">{filter.count}</span></Button
			>
		{/each}
	</div>
	<div class="search">
		<TextInput
			type="search"
			autocomplete="off"
			ariaLabel="Поиск по строкам"
			placeholder="Название или артикул"
			bind:value={review.search}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
		</TextInput>
	</div>
</div>
{#if review.lastPage || review.search || review.total > 100}
	<div class="stock-load-line stock-load-muted">
		<span
			>В фильтре {countLabel(review.filtered.length, t.rows)}. Общие отметки действуют на всех
			страницах.</span
		>
		{#if review.lastPage}{@render paginator()}{/if}
		{#if review.firstError}<Button variant="ghost" onclick={() => jumpTo(review.firstError!)}
				>{t.firstError}</Button
			>{/if}
	</div>
{/if}
{#if review.numericSkus.length}
	<Callout tone="warning" title="Excel мог убрать начальные нули. Сверьте коды с прайсом">
		<div class="sku-examples">
			Числовые артикулы в фильтре · {countLabel(review.numericSkus.length, t.rows)} · {review.numericSkus
				.slice(0, 3)
				.map((line) => line.row.sku)
				.join(', ')}
		</div>
		{#snippet actions()}
			<Button size="sm" disabled={review.pending} onclick={review.confirmNumericSkus}
				>Подтвердить все</Button
			>
		{/snippet}
	</Callout>
{/if}
<div class="rows" class:narrow={display.narrow} bind:this={container} tabindex="-1">
	<div class="stock-load-grid headings stock-load-muted">
		{#if !display.narrow}
			<span>№</span><span>Наименование и код</span><span class="price">Цена</span>
		{/if}
		{#each targets as target (target)}
			<div class="bulk">{@render bulk(target)}</div>
		{/each}
		{#if !display.narrow}<span>Действие</span>{/if}
	</div>
	{#each review.visible as line (line.row.source_row)}
		<LoadRow
			{line}
			{review}
			{targets}
			{categories}
			{onshowdeleted}
			{jumpTo}
			expanded={expanded === line.row.source_row}
			toggle={() => (expanded = expanded === line.row.source_row ? null : line.row.source_row)}
		/>
	{:else}
		<div class="empty stock-load-muted">{ru.common.nothingFound}</div>
	{/each}
</div>
{#if review.lastPage}{@render paginator()}{/if}
<div class="stock-load-line stock-load-muted">
	<span class="stock-load-note"
		><Info size={16} aria-hidden="true" />
		{#if source.stock && app.can('stock_create')}
			{#if source.usePrice}Количество новых позиций — 0. Цена берётся из выбранных данных.
			{:else}Количество и цена новых позиций — 0.{#if source.catalog}
					Цена поставщика останется в справочнике.{/if}{/if}
		{:else}Остатки и цены складских позиций не изменятся.{/if}
	</span>
	{#if review.summary.empty}
		<span
			>Пустых строк с учётом исходника — {review.summary.empty}. Всего пропусков — {review.summary
				.skipped}.</span
		>
	{/if}
	{#if review.firstError && !review.lastPage && !review.search && review.total <= 100}
		<Button variant="ghost" size="sm" onclick={() => jumpTo(review.firstError!)}
			>{t.firstError}</Button
		>
	{/if}
</div>

<style>
	.sku-examples {
		overflow-wrap: anywhere;
	}
	.rows {
		--load-grid: var(--space-8) minmax(0, 1fr) minmax(0, 6rem) repeat(2, minmax(0, 8.5rem))
			minmax(0, 15rem);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		overflow: clip;
	}
	.rows:has(.bulk:only-of-type) {
		--load-grid: var(--space-8) minmax(0, 1fr) minmax(0, 7rem) minmax(0, 9rem) minmax(0, 15rem);
	}
	.rows :global(.stock-load-grid) {
		display: grid;
		grid-template-columns: var(--load-grid);
		gap: var(--space-2);
		padding: var(--space-2);
		align-items: center;
	}
	.rows .headings {
		background: var(--surface-2);
		font-weight: 600;
		padding-block: var(--space-1);
	}
	.rows.narrow .headings {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-around;
	}
	.headings .price {
		text-align: right;
	}
	.bulk {
		justify-self: center;
	}
	.filters,
	.pages {
		display: flex;
		gap: var(--space-1-5);
		align-items: center;
		flex-wrap: wrap;
	}
	.pages {
		justify-content: center;
	}
	.filters :global(.btn) {
		border-radius: var(--radius-full);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.filters :global(.btn[aria-pressed='true']) {
		background: var(--accent-soft);
		color: var(--accent-text);
		border-color: transparent;
		font-weight: 600;
	}
	.filters .num {
		margin-inline-start: var(--space-1);
	}
	.search {
		flex: 0 1 18rem;
		min-width: 0;
	}
	.empty {
		padding: var(--space-4);
		text-align: center;
	}
	:global([data-width='xs']) .search {
		flex: 1 1 100%;
	}
	:global([data-width='xs']) .filters {
		gap: var(--space-1);
	}
	:global([data-width='xs']) .filters :global(.btn) {
		padding-inline: var(--space-1-5);
	}
	:global([data-width='xs']) .rows {
		border: 0;
	}
</style>
