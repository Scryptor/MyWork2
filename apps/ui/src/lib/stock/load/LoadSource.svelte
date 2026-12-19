<script lang="ts">
	import ClipboardPaste from '@lucide/svelte/icons/clipboard-paste';
	import FileSpreadsheet from '@lucide/svelte/icons/file-spreadsheet';
	import Info from '@lucide/svelte/icons/info';
	import PackagePlus from '@lucide/svelte/icons/package-plus';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import type { StockCategory } from '$api/StockCategory';
	import type { StockSourceDelimiter } from '$api/StockSourceDelimiter';
	import type { StockSourceEncoding } from '$api/StockSourceEncoding';
	import { app } from '#lib/app/context.svelte.js';
	import { formatBytes, countLabel } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import { pointName } from '../places.js';
	import StockCategoryPicker from '../StockCategoryPicker.svelte';
	import LoadColumns from './LoadColumns.svelte';
	import type { LoadSource } from './source.svelte.js';

	let {
		source,
		remaining = false,
		categories,
		suppliers,
		supplierError,
		retrySuppliers
	}: {
		source: LoadSource;
		remaining?: boolean;
		categories: StockCategory[];
		suppliers: string[];
		supplierError: boolean;
		retrySuppliers: () => void;
	} = $props();
	const t = ru.stock.load;
	const modeChoices = [
		{ value: 'paste' as const, label: t.paste, icon: ClipboardPaste },
		{ value: 'file' as const, label: t.file, icon: FileSpreadsheet }
	];
	const encodings: { value: StockSourceEncoding; label: string }[] = [
		{ value: 'utf8', label: 'UTF-8' },
		{ value: 'windows1251', label: 'Windows-1251' }
	];
	const delimiters: { value: StockSourceDelimiter; label: string }[] = [
		{ value: 'semicolon', label: 'Точка с запятой' },
		{ value: 'comma', label: 'Запятая' },
		{ value: 'tab', label: 'Табуляция' }
	];
	const canCreate = $derived(app.can('stock_create'));
	const points = $derived([
		...(source.missingPoint
			? [{ value: source.point, label: pointName(app.points, source.point), disabled: true }]
			: []),
		...app.activePoints.map((p) => ({ value: p.id, label: p.name })),
		{ value: 0, label: ru.stock.map.noPoint }
	]);
	let drop = $state<FileDrop>();
</script>

{#if !remaining}
	<div class="stock-load-line modes">
		<SegmentedControl label="Источник" options={modeChoices} bind:value={source.mode} />
		<div class="targets">
			<span class="stock-load-muted">Куда добавить</span>
			<Checkbox
				label={t.catalog}
				bind:checked={source.catalog}
				disabled={!source.stock || !canCreate}
			/>
			<Checkbox label={t.stock} bind:checked={source.stock} disabled={!source.catalog} />
		</div>
	</div>
	{#if !canCreate}
		<div class="stock-load-muted stock-load-note">
			<Info size={16} aria-hidden="true" />Можно обновлять предложения и связывать их с
			существующими позициями. Для добавления нужно право создания.
		</div>
	{/if}
	<div class="settings" class:paste={source.mode === 'paste'}>
		{#if source.mode === 'paste'}
			<Textarea
				label="Список наименований"
				placeholder="Дисплей iPhone 13, чёрный&#10;Модуль Galaxy A52 OLED"
				minRows={5}
				maxRows={7}
				bind:value={source.text}
				hint="По одному наименованию на строку. Столбцы разделяйте табуляцией, запятые останутся в названии."
			/>
		{:else}
			<div class="file">
				<!-- FileDrop с фильтром молча пропускает иной формат. Здесь показываем причину отказа. -->
				<FileDrop
					label="Файл CSV или XLSX"
					accept=""
					multiple={false}
					paste={false}
					showChoose={false}
					bind:this={drop}
					onfiles={(files) => source.pick(files[0]!)}
				>
					<div class="file-row">
						<FileSpreadsheet size={20} aria-hidden="true" />
						<div>
							{#if source.file}
								<strong>{source.file.name}</strong>
								<div class="stock-load-muted">
									{formatBytes(source.file.size)}{#if source.sheets.length}
										· {countLabel(source.sheets.length, ['лист', 'листа', 'листов'])}{/if}
								</div>
							{:else}
								<strong>CSV или XLSX до 8 МиБ</strong>
								<div class="stock-load-muted">Перетащите сюда один файл</div>
							{/if}
						</div>
						<Button variant="ghost" size="sm" onclick={() => drop?.open()}
							>{source.file ? 'Заменить' : 'Обзор'}</Button
						>
					</div>
				</FileDrop>
			</div>
			{#if source.sheets.length}
				<Select
					label="Лист"
					items={source.sheets.map((label, value) => ({ value, label }))}
					bind:value={
						() => source.options.sheet ?? 0,
						(v) => {
							if (v !== null && v !== source.options.sheet)
								source.reread({ format: 'xlsx', sheet: v });
						}
					}
				/>
			{:else if source.file && source.options.format === 'csv'}
				<Select
					label="Кодировка"
					items={encodings}
					placeholder="Автоматически"
					bind:value={
						() => source.options.encoding ?? null,
						(v) => {
							if (v) source.reread({ ...source.options, encoding: v });
						}
					}
				/>
				<Select
					label="Разделитель"
					items={delimiters}
					placeholder="Автоматически"
					bind:value={
						() => source.options.delimiter ?? null,
						(v) => {
							if (v) source.reread({ ...source.options, delimiter: v });
						}
					}
				/>
			{/if}
		{/if}
		{#if source.catalog}
			<div class="supplier">
				<Combobox
					label={ru.stock.catalog.supplier}
					placeholder={ru.stock.catalog.noSupplier}
					items={suppliers.map((value) => ({ value }))}
					bind:value={source.supplier}
					error={source.longSupplier ? 'Введите не больше 200 знаков' : undefined}
				/>
				{#if supplierError}
					<span class="stock-load-note"
						><TriangleAlert size={16} aria-hidden="true" />Не удалось загрузить список. Введите
						поставщика вручную.</span
					>
					<Button size="sm" onclick={retrySuppliers}>{ru.common.retry}</Button>
				{/if}
			</div>
		{/if}
	</div>
	{#if source.reading}<span role="status">Читаем данные…</span>{/if}
	{#if source.error}
		<Callout tone="danger">
			<div class="stock-load-note">
				<TriangleAlert size={16} aria-hidden="true" />{source.error}
			</div>
			{#if source.retryable}<Button onclick={source.retry}>{ru.common.retry}</Button>{/if}
		</Callout>
	{/if}
	{#if source.table?.rows.length}
		<LoadColumns {source} />
	{/if}
	{#if !source.catalog}
		<div class="stock-load-line stock-load-muted">
			<span class="stock-load-note"
				><Info size={16} aria-hidden="true" />Только на склад. Поставщик и его артикул не
				сохранятся.</span
			>
			<Button variant="ghost" size="sm" onclick={() => (source.catalog = true)}
				>Включить справочник</Button
			>
		</div>
	{/if}
{:else}
	<span class="stock-load-note stock-load-muted"
		><Info size={16} aria-hidden="true" />
		Проверяем только оставшиеся строки. Чтобы заменить список или файл, закройте форму и начните новый
		импорт.</span
	>
{/if}
{#if source.stock && canCreate}
	<section class="stock-load-section">
		<h4><PackagePlus size={16} aria-hidden="true" />Новые позиции склада</h4>
		<div class="settings">
			<StockCategoryPicker {categories} bind:value={source.category} />
			<Select
				label="Точка"
				items={points}
				error={source.missingPoint ? 'Выберите действующую точку' : undefined}
				bind:value={
					() => source.point,
					(v) => {
						if (v !== null) source.point = v;
					}
				}
			/>
			<div class="price">
				<Checkbox label={t.price} bind:checked={source.usePrice} disabled={!source.hasPrice} />
				<div class="hint stock-load-muted">
					{!source.hasPrice
						? 'Без столбца цены в карточке будет 0'
						: source.usePrice
							? source.catalog
								? 'Цена попадёт и в новую карточку'
								: 'Цена из файла попадёт в новую карточку'
							: source.catalog
								? 'Пока цена только в справочнике'
								: 'В новой карточке будет 0'}
				</div>
			</div>
		</div>
		{#if source.mapping.columns.includes('category_path')}
			<div class="stock-load-muted">
				Общая категория применяется только при пустой ячейке. Для вложенной категории укажите путь
				через «›».
			</div>
		{/if}
	</section>
{/if}

<style>
	.hint {
		padding-left: var(--space-6);
	}
	.targets,
	.file-row,
	.settings {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-4);
	}
	.settings {
		align-items: flex-start;
		gap: var(--space-3);
	}
	.settings > :global(*) {
		flex: 1 1 10rem;
		min-width: 0;
	}
	.settings.paste > :global(:first-child) {
		flex: 2 1 22rem;
	}
	.settings > .file {
		flex: 1.5 1 15rem;
		align-self: flex-end;
	}
	.settings > .supplier {
		flex: 1 1 12rem;
	}
	.file-row {
		gap: var(--space-2);
	}
	.file-row :global(svg) {
		color: var(--accent-text);
		flex: none;
	}
	.file-row > div {
		flex: 1 1 7rem;
		min-width: 0;
	}
	.file-row :global(.btn) {
		margin-left: auto;
	}
	.file :global(.drop) {
		padding: var(--space-2) var(--space-3);
	}
	.settings > .price {
		align-self: flex-end;
		flex: 1.25 1 14rem;
	}
	:global([data-width='xs']) .settings > :global(*) {
		flex-basis: 100%;
	}
	:global([data-width='xs']) .modes :global(.seg) {
		display: flex;
		flex: 1 1 100%;
		border-color: transparent;
	}
	:global([data-width='xs']) .modes :global(.seg label) {
		flex: 1 1 auto;
		justify-content: center;
		white-space: normal;
		min-width: 0;
		padding: var(--space-1);
		height: auto;
		min-height: var(--touch-target);
	}
	:global([data-width='xs']) .targets {
		gap: 0 var(--space-4);
	}
	:global([data-width='xs']) .targets > span {
		display: none;
	}
</style>
