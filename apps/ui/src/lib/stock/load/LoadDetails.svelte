<script lang="ts">
	import Pencil from '@lucide/svelte/icons/pencil';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import type { StockCategory } from '$api/StockCategory';
	import type { StockItemRef } from '$api/StockItemRef';
	import type { StockLoadChoice } from '$api/StockLoadChoice';
	import type { StockLoadField } from '$api/StockLoadField';
	import type { StockLoadRow } from '$api/StockLoadRow';
	import { app } from '#lib/app/context.svelte.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import StockCategoryPicker from '../StockCategoryPicker.svelte';
	import { categoryPath } from '../categories.js';
	import { automatic, editable, skip, type ReviewLine } from './decisions.js';
	import { fields, labels } from './mapping.js';
	import type { LoadReview } from './review.svelte.js';
	import LoadEdit from './LoadEdit.svelte';
	import LoadLinkSearch from './LoadLinkSearch.svelte';

	let {
		line,
		review,
		categories,
		jumpTo,
		onshowdeleted
	}: {
		line: ReviewLine;
		review: LoadReview;
		categories: StockCategory[];
		jumpTo: (row: number) => void;
		onshowdeleted?: (id: number) => void;
	} = $props();
	const t = ru.stock.load;
	const options = $derived(review.input!.options);
	const currency = $derived(review.preview!.currency);
	const number = $derived(line.row.source_row);
	const r = $derived(line.review);
	const choice = $derived(editable(line));
	const current = $derived(line.choice === r.choice && !line.corrected && !!r.choice);
	const allowed = $derived(r.allowed ?? []);
	const update = $derived(typeof choice.offer === 'object' ? choice.offer.update : []);
	const separate = $derived(allowed.includes('create_separate'));
	const canCreate = $derived(separate || allowed.includes('create'));
	const canLink = $derived(allowed.includes('link') && (!!r.offer || choice.offer === 'insert'));
	const category = $derived(current ? r.choice?.category : choice.category);
	const categoryId = $derived(typeof category === 'object' ? category.id : null);
	const numeric = $derived(
		options.catalog && line.row.cells?.some((c) => c.field === 'sku' && c.kind === 'number')
	);
	const conflict = $derived(r.conflict_with ?? r.duplicate_of);
	let editing = $state(false);
	let linking = $state(false);
	const money = (v?: number) => (v === undefined ? '—' : formatMoney(v, { currency }));

	function cell(row: StockLoadRow, field: StockLoadField) {
		const meta = row.cells?.find((c) => c.field === field);
		const kind = meta?.kind;
		const label =
			kind === 'formula'
				? 'Формула'
				: kind === 'error'
					? 'Ошибка'
					: kind === 'unsupported'
						? 'Не поддерживается'
						: undefined;
		return [row[field], meta?.currency, label].filter(Boolean).join(' ') || '—';
	}
	function before(field: StockLoadField) {
		if (field === 'price') return money(r.offer?.price);
		if (field === 'sku') return line.row.sku ?? '—';
		return (r.offer?.[field] ?? line.row[field]?.trim()) || '—';
	}
	function title(field: string) {
		if (fields.some((f) => field === f)) return labels[field as StockLoadField];
		if (field === 'service_point_id') return 'Точка';
		if (field === 'category_id') return 'Категория';
		return field === 'offer' ? 'Справочник' : 'Склад';
	}
	function choose(next: StockLoadChoice) {
		if (next.stock === 'skip' || typeof next.stock === 'object' || next.offer !== 'skip')
			delete next.use_saved;
		review.choose(number, next);
	}
	function setNumeric(confirm: boolean) {
		const next = { ...(line.requested ?? automatic) };
		if (confirm) next.confirm_numeric_sku = true;
		else delete next.confirm_numeric_sku;
		choose(next);
	}
	function fieldChoice(field: StockLoadField, checked: boolean) {
		const selected = checked ? [...update, field] : update.filter((f) => f !== field);
		const next = { ...choice, offer: selected.length ? { update: selected } : ('skip' as const) };
		if ((!selected.length || choice.use_saved) && typeof next.stock !== 'object')
			next.stock = 'skip';
		choose(next);
	}
	function create(saved = false) {
		const next = {
			...choice,
			stock: separate ? ('create_separate' as const) : ('create' as const)
		};
		if (saved) {
			next.offer = 'skip';
			next.use_saved = true;
		}
		choose(next);
	}
	function link(target: StockItemRef) {
		choose({
			...choice,
			stock: { link: { id: target.id, version: target.version } },
			category: 'auto'
		});
		linking = false;
	}
	function selectCategory(id: number | null) {
		const base = line.requested ?? automatic;
		choose({
			...base,
			stock: separate ? 'create_separate' : 'create',
			category: id ? { id } : 'none'
		});
	}
	function skipStock() {
		choose({ ...(line.requested ?? automatic), stock: 'skip', category: 'auto' });
	}
</script>

{#if !line.corrected}
	{#if line.changed}
		<div class="problem stock-load-note" data-problem tabindex="-1">
			<TriangleAlert size={16} aria-hidden="true" />Предложение изменилось. Сверьте данные и
			выберите действия заново.
		</div>
	{/if}
	{#each r.errors ?? [] as error (error)}
		<div class="problem stock-load-note" data-problem tabindex="-1">
			<TriangleAlert size={16} aria-hidden="true" />
			<span>Строка {number} · {title(error.field)}. {error.message}</span>
		</div>
	{/each}
	{#if conflict}
		<div class="line" data-problem tabindex="-1">
			<span class="stock-load-note"
				><TriangleAlert size={16} aria-hidden="true" />
				{r.duplicate_of
					? 'Повтор уже есть в списке.'
					: r.errors?.some((e) => e.field === 'stock')
						? 'Оставьте одну позицию для склада.'
						: 'Оставьте одну версию, остальные пропустите или исправьте.'}
			</span>
			<Button size="sm" onclick={() => jumpTo(conflict!)}>К строке {conflict}</Button>
		</div>
	{/if}
	{#if r.status === 'hidden'}
		<div class="stock-load-note">
			<TriangleAlert size={16} aria-hidden="true" />Сначала верните скрытое предложение в
			справочнике, затем проверьте строки снова.
		</div>
	{:else if r.status === 'no_access'}
		<div class="stock-load-note">
			<TriangleAlert size={16} aria-hidden="true" />Нет прав на действия с этой строкой.
		</div>
	{/if}
{/if}

<div class="values">
	<strong>Исходные данные · строка {number}</strong>
	{#each fields as field (field)}
		{#if (field !== 'sku' || options.catalog) && (line.original[field] || line.row[field] || line.original.cells?.some((c) => c.field === field))}
			<div>
				<span class="stock-load-muted">{labels[field]}</span>
				<span
					>{cell(line.original, field)}{#if cell(line.original, field) !== cell(line.row, field)}
						→ {cell(line.row, field)}{/if}</span
				>
			</div>
		{/if}
	{/each}
</div>

{#if !line.corrected}
	{#if numeric}
		<Checkbox
			label={'Подтверждаю числовой артикул ' + line.row.sku}
			bind:checked={() => !!choice.confirm_numeric_sku, setNumeric}
		/>
	{/if}
	{#if r.offer}
		{@const state = r.offer.link}
		<div class="values">
			<strong>В справочнике · {before('name')}</strong>
			{#each fields as field (field)}
				{#if r.differences?.includes(field)}
					{@const description =
						labels[field] +
						' · ' +
						before(field) +
						' → ' +
						(field === 'price' ? money(r.price) : line.row[field]!.trim())}
					{#if allowed.includes('update')}
						<Checkbox
							label={description}
							bind:checked={() => update.includes(field), (v) => fieldChoice(field, v)}
						/>
					{:else}
						<span>{description}</span>
					{/if}
				{:else if field !== 'name' && before(field) !== '—'}
					<div>
						<span class="stock-load-muted">{labels[field]}</span><span>{before(field)}</span>
					</div>
				{/if}
			{/each}
			{#if r.differences?.length}
				<span class="stock-load-muted"
					>{allowed.includes('update')
						? 'Обновятся только отмеченные поля. Пустые ячейки сохранят прежние значения.'
						: 'Для изменения предложений нужно право редактирования склада.'}</span
				>
			{/if}
			{#if state.kind === 'live'}
				<span
					>Уже связано с арт. {state.id} · {state.display_name}. Данные позиции останутся прежними.</span
				>
			{:else if state.kind === 'deleted' && app.can('stock_delete') && onshowdeleted}
				<Button onclick={() => onshowdeleted?.(state.id)}
					>{ru.stock.catalog.deleted(state.id)}</Button
				>
			{:else if state.kind !== 'free'}
				<span>{ru.stock.catalog.unavailable}</span>
			{/if}
		</div>
	{/if}
	{#if r.similar}
		<div class="values">
			<strong class="stock-load-note"
				><TriangleAlert size={16} aria-hidden="true" />Другое предложение с таким названием · {r
					.similar.total}</strong
			>
			{#each r.similar.examples as item (item.id)}
				<span>{item.name} · {item.sku || 'Без кода'}</span>
			{/each}
			<span
				>Сверьте код в справочнике или явно создайте другое предложение. Связь не переносится.</span
			>
			<div class="line">
				{#if allowed.includes('insert')}
					<Button onclick={() => choose({ ...choice, offer: 'insert' })}
						>Создать другое предложение</Button
					>
					{#if options.stock}<Button
							onclick={() => choose({ ...choice, offer: 'skip', stock: 'skip' })}
							>Без предложения</Button
						>{/if}
				{/if}
			</div>
		</div>
	{/if}
	{#if r.matches}
		<div class="values">
			<strong>Совпадения на складе · {r.matches.total}</strong>
			{#each r.matches.examples as item (item.id)}
				{#if !item.deleted || app.can('stock_delete')}
					<div class="match">
						<span
							>{[ru.stock.article(item.id), item.display_name, item.model, item.color]
								.filter(Boolean)
								.join(' · ')}</span
						>
						{#if item.deleted && onshowdeleted}
							<Button onclick={() => onshowdeleted?.(item.id)}
								>{ru.stock.catalog.deleted(item.id)}</Button
							>
						{:else if !item.deleted && canLink}
							<Button onclick={() => link(item)}>{t.link(item.id)}</Button>
						{/if}
					</div>
				{/if}
			{/each}
		</div>
	{/if}
	{#if current && r.target}
		<strong
			>{t.link(r.target.id)} · {[r.target.display_name, r.target.model, r.target.color]
				.filter(Boolean)
				.join(' · ')}</strong
		>
	{/if}
	{#if current && r.item_price !== undefined}
		<strong
			>Новая позиция · {r.item_name ?? line.row.name.trim()} · {money(r.item_price)} · {categoryPath(
				categories,
				categoryId
			)}
			{#if options.catalog}
				· {r.offer || choice.offer === 'insert'
					? 'со связью с предложением'
					: 'без связи'}{/if}</strong
		>
	{/if}
	<div class="line">
		{#if canCreate}
			{#if r.differences?.length}
				{#if allowed.includes('use_saved') || update.length}
					<Button onclick={() => create(true)}
						>Создать по сохранённому предложению{separate ? ' отдельно' : ''}</Button
					>
				{/if}
				{#if allowed.includes('update')}
					<Button disabled={!update.length} onclick={() => create()}
						>Обновить выбранные поля и создать{separate ? ' отдельно' : ''}</Button
					>
				{/if}
			{:else}
				<Button onclick={() => create()}
					>{separate
						? 'Создать отдельно'
						: options.catalog && !r.offer && choice.offer === 'skip'
							? 'Создать без связи'
							: 'Создать позицию'}</Button
				>
			{/if}
		{/if}
		{#if canLink}
			<Button onclick={() => (linking = true)}>Найти на складе</Button>
		{/if}
		{#if canCreate || canLink || r.errors?.some((e) => e.field === 'stock')}
			<Button onclick={skipStock}>Пропустить склад</Button>
		{/if}
	</div>
	{#if canCreate && (r.errors?.some((e) => e.field === 'category_id' || (e.field === 'category_path' && ['unknown', 'ambiguous'].includes(e.code))) || r.item_price !== undefined)}
		<div class="line category">
			<StockCategoryPicker {categories} value={categoryId} onchange={selectCategory} />
			<Button onclick={() => selectCategory(null)}>Без категории</Button>
		</div>
	{/if}
{/if}
<div class="line">
	<Button icon={Pencil} onclick={() => (editing = true)}>Исправить строку</Button>
	<Button onclick={() => choose({ ...skip })}>Пропустить строку</Button>
	{#if line.requested}
		<Button onclick={() => choose({ ...automatic })}>Вернуть автоматический выбор</Button>
	{/if}
</div>

{#if editing}
	<LoadEdit
		{line}
		catalog={options.catalog}
		{currency}
		onapply={(row) => review.correct(number, row)}
		onclose={() => (editing = false)}
	/>
{/if}
{#if linking}
	<LoadLinkSearch onpick={link} onclose={() => (linking = false)} />
{/if}

<style>
	.line {
		display: flex;
		gap: var(--space-2);
		align-items: center;
		flex-wrap: wrap;
	}
	.line:empty {
		display: none;
	}
	.category {
		align-items: flex-end;
	}
	.category :global(.field) {
		flex: 1 1 15rem;
	}
	.problem {
		color: var(--danger-text);
	}
	.values {
		display: grid;
		gap: var(--space-1);
		grid-template-columns: minmax(0, 1fr);
	}
	.values > div:not(.line) {
		display: flex;
		align-items: baseline;
		gap: var(--space-1) var(--space-3);
		flex-wrap: wrap;
	}
	.values > div > span:first-child {
		min-width: min(9rem, 100%);
	}
	.values .match {
		align-items: center;
		justify-content: space-between;
	}
</style>
