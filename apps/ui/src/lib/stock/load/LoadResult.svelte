<script lang="ts">
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import type { StockLoadReview } from '$api/StockLoadReview';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import ProgressBar from '#lib/ui/ProgressBar.svelte';
	import type { LoadWriter } from './apply.svelte.js';
	import { pageSize } from './review.svelte.js';

	let {
		writer,
		skipped,
		emptyRows,
		onopenitem,
		oncatalog,
		onallpoints
	}: {
		writer: LoadWriter;
		skipped: StockLoadReview[];
		emptyRows: number;
		onopenitem?: (id: number) => void;
		oncatalog?: () => void;
		onallpoints?: () => void;
	} = $props();
	const t = ru.stock.load;
	const summary = $derived(writer.summary);
	const current = $derived(writer.current);
	const completed = $derived(!writer.pending && !current);
	let itemsPage = $state(0);
	let reasonsPage = $state(0);
	function reason(row: StockLoadReview) {
		if (row.errors?.length) return row.errors.map((e) => e.message).join(' ');
		if (row.duplicate_of) return 'Повтор строки ' + row.duplicate_of;
		return {
			ready: 'Пропуск',
			empty: 'Пустая строка',
			skipped: 'Снята отметка',
			invalid: 'Проверьте данные',
			duplicate: 'Повтор',
			conflict: 'Конфликт строк',
			compare: 'Нужна сверка',
			hidden: 'Предложение скрыто',
			linked: 'Уже связано',
			unchanged: 'Без изменений',
			no_access: 'Нет прав'
		}[row.status];
	}
</script>

{#snippet pages(page: number, count: number, go: (index: number) => void)}
	{#if count > pageSize}
		<div class="stock-load-line">
			<Button disabled={!page} onclick={() => go(page - 1)}>Предыдущая страница</Button>
			<span class="stock-load-muted">Страница {page + 1} из {Math.ceil(count / pageSize)}</span>
			<Button disabled={(page + 1) * pageSize >= count} onclick={() => go(page + 1)}
				>Следующая страница</Button
			>
		</div>
	{/if}
{/snippet}

<div class="stock-load-line num" aria-live="polite">
	<strong class="stock-load-note">
		{#if completed}<CircleCheck size={16} aria-hidden="true" />{/if}
		Подтверждено {writer.done} из {countLabel(writer.total, t.rows)}
	</strong>
	{#if current}<span>Часть {current.batch_no} из {current.batch_count}</span>{/if}
</div>
<ProgressBar label="Подтверждённые строки" value={writer.done} max={writer.total} />
{#if writer.uncertain && current}
	<Callout tone="warning">
		<div class="stock-load-note">
			<TriangleAlert size={16} aria-hidden="true" />
			<div>
				Неизвестен итог для {countLabel(current.rows.length, ['строки', 'строк', 'строк'])}. {t.unknown}
			</div>
		</div>
	</Callout>
{/if}
{#if writer.error}
	<Callout tone="danger">
		<div class="stock-load-note"><TriangleAlert size={16} aria-hidden="true" />{writer.error}</div>
	</Callout>
{:else if current && writer.stopped}
	<span
		>{writer.pending
			? 'Дождёмся ответа и остановимся.'
			: 'Импорт остановлен. Готовые части сохранены.'}</span
	>
{/if}
{#if writer.done}
	<div class="summary num">
		<div>Новых предложений <strong>{summary.insert_offers}</strong></div>
		<div>Обновлено предложений <strong>{summary.update_offers}</strong></div>
		<div>Новых позиций <strong>{summary.create_items}</strong></div>
		<div>Связей с позициями <strong>{summary.link_existing}</strong></div>
	</div>
{/if}
{#if completed}
	{#if oncatalog && (summary.insert_offers || summary.update_offers || summary.link_existing)}
		<div><Button onclick={oncatalog}>Открыть справочник</Button></div>
	{/if}
	{#if writer.created.length}
		<section class="stock-load-section">
			<h4>Новые позиции с нулевым остатком</h4>
			{#if onallpoints}<div class="stock-load-line">
					<span class="stock-load-muted">Фильтры списка могут скрывать новые позиции.</span>
					<Button onclick={onallpoints}>Все точки</Button>
				</div>{/if}
			{#each writer.created.slice(itemsPage * pageSize, (itemsPage + 1) * pageSize) as item (item.id)}
				<div class="stock-load-line">
					<span>{item.sourceRow} · {item.name}</span>
					{#if onopenitem}<Button onclick={() => onopenitem?.(item.id)}
							>Открыть позицию · арт. {item.id}</Button
						>{/if}
				</div>
			{/each}
			{@render pages(itemsPage, writer.created.length, (i) => (itemsPage = i))}
		</section>
	{/if}
{/if}
{#if !writer.pending && (skipped.length || emptyRows)}
	<section class="stock-load-section">
		<h4>Пропущено {countLabel(skipped.length + emptyRows, t.rows)}</h4>
		{#if emptyRows}<span>Пустых строк в источнике · {emptyRows}</span>{/if}
		{#each skipped.slice(reasonsPage * pageSize, (reasonsPage + 1) * pageSize) as line (line.source_row)}
			<span>Строка {line.source_row} · {reason(line)}</span>
		{/each}
		{@render pages(reasonsPage, skipped.length, (i) => (reasonsPage = i))}
	</section>
{/if}

<style>
	.summary {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 15rem), 1fr));
		gap: var(--space-2) var(--space-4);
		padding: var(--space-3);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.summary div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-2);
		align-items: baseline;
		color: var(--text-2);
	}
	.summary strong {
		color: var(--text);
	}
</style>
