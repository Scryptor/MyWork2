import type { StockLoadField } from '$api/StockLoadField';
import type { StockLoadInput } from '$api/StockLoadInput';
import type { StockSourceOptions } from '$api/StockSourceOptions';
import type { StockSourceTable } from '$api/StockSourceTable';
import { ApiError, errorReason } from '#lib/api/client.js';
import { readStockSource } from '#lib/api/stock-catalog.js';
import { app } from '#lib/app/context.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import { MAX_TEXT_CHARS } from '../fields.js';
import { assignColumn, defaultMapping, mapSource, type ColumnMapping } from './mapping.js';

type Mode = 'paste' | 'file';
type Defaults = { categoryId: number | null; preferredPoint?: number | null };
const maxBytes = 8 * 1024 * 1024;
const t = ru.stock.load;

export function createLoadSource(
	{ preferredPoint, categoryId }: Defaults,
	invalidate: () => void,
	updateOptions: (options: StockLoadInput['options']) => void
) {
	const suggested = preferredPoint === undefined ? app.point : preferredPoint;
	const points = app.activePoints;
	let point = $state(
		points.find((p) => p.id === suggested)?.id ??
			(preferredPoint === undefined && points.length === 1 ? points[0]!.id : 0)
	);
	let category = $state(categoryId);
	let mode = $state<Mode>('paste');
	let text = $state('');
	let file = $state.raw<File>();
	let table = $state.raw<StockSourceTable>();
	let options = $state.raw<StockSourceOptions>({ format: 'paste' });
	let sheets = $state.raw<string[]>([]);
	let mapping = $state.raw<ColumnMapping>({ header: false, columns: [] });
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- учитывается только в обработчике смены заголовка
	const assigned = new Set<number>();
	let supplier = $state('');
	let catalog = $state(true);
	let stock = $state(false);
	let usePrice = $state(false);
	let error = $state('');
	let attempted = $state(false);
	let dirty = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let reading = $state.raw<Promise<boolean>>();
	let request: AbortController | undefined;
	const count = $derived((table?.rows.length ?? 0) - (mapping.header ? 1 : 0));
	const canCreate = $derived(app.can('stock_create'));
	const missingPoint = $derived(
		stock && canCreate && point !== 0 && !app.activePoints.some((p) => p.id === point)
	);
	const longSupplier = $derived(catalog && Array.from(supplier).length > MAX_TEXT_CHARS);
	const missingName = $derived(!!table && !mapping.columns.includes('name'));
	const hasPrice = $derived(mapping.columns.includes('price'));

	function change() {
		invalidate();
		dirty = true;
		attempted = false;
	}
	function clear() {
		clearTimeout(timer);
		request?.abort();
		reading = undefined;
		table = undefined;
		assigned.clear();
		mapping = { header: false, columns: [] };
		error = '';
		usePrice = false;
		change();
	}
	function remap(next: ColumnMapping) {
		if (next === mapping) return;
		const wasPrice = mapping.columns.indexOf('price');
		mapping = next;
		if (wasPrice !== mapping.columns.indexOf('price')) usePrice = stock && !catalog && hasPrice;
		change();
	}

	async function read(body: File | string, settings: StockSourceOptions) {
		if (
			(typeof body === 'string' ? new TextEncoder().encode(body).byteLength : body.size) > maxBytes
		) {
			error = t.readLimit;
			return false;
		}
		const signal = (request = new AbortController()).signal;
		try {
			const loaded = await readStockSource(settings, body, signal);
			if (signal.aborted) return false;
			if (!Array.isArray(loaded?.rows) || !loaded.options || !Array.isArray(loaded.sheets))
				throw new Error();
			options = loaded.options;
			sheets = loaded.sheets;
			table = loaded;
			remap(defaultMapping(loaded));
			if (!loaded.rows.length)
				error = 'Нет заполненных строк. Проверьте лист или выберите другой источник.';
			return !!loaded.rows.length;
		} catch (e) {
			if (signal.aborted) return false;
			error = e instanceof ApiError && e.status === 413 ? t.readLimit : errorReason(e);
			// Даже если первый лист нарушает пределы, второй можно выбрать по номеру.
			if (
				settings.format === 'xlsx' &&
				!sheets.length &&
				e instanceof ApiError &&
				e.status === 422
			) {
				try {
					const meta = await readStockSource({ format: 'xlsx', sheets_only: true }, body, signal);
					if (!signal.aborted) sheets = meta.sheets;
				} catch {
					// Сохраняем исходную причину отказа чтения книги.
				}
			}
			return false;
		}
	}
	function start() {
		clearTimeout(timer);
		const body = mode === 'paste' ? text : file;
		if (!body || error) return Promise.resolve(false);
		const task = read(body, options);
		reading = task;
		void task.finally(() => {
			if (task === reading) reading = undefined;
		});
		return task;
	}
	function pick(next: File) {
		clear();
		sheets = [];
		file = next;
		if (!/\.(csv|xlsx)$/i.test(next.name)) {
			file = undefined;
			error = 'Выберите файл CSV или XLSX. Для старой книги Excel сначала сохраните копию в XLSX.';
			return;
		}
		options = { format: /\.csv$/i.test(next.name) ? 'csv' : 'xlsx' };
		void start();
	}
	function reread(next: StockSourceOptions) {
		clear();
		options = next;
		void start();
	}
	function schedule() {
		clear();
		sheets = [];
		options = { format: 'paste' };
		if (text.trim()) timer = setTimeout(start, 250);
	}
	async function prepare() {
		if (!table && !error && !(await (reading ?? start()))) return false;
		attempted = true;
		return !!table && !error && !missingName && count > 0 && !longSupplier && !missingPoint;
	}
	function previewOptions(): StockLoadInput['options'] {
		const create = stock && canCreate;
		return {
			catalog,
			stock,
			supplier: catalog ? supplier : '',
			use_price: create && usePrice && hasPrice,
			...(create && point ? { service_point_id: point } : {}),
			...(create && category ? { category_id: category } : {})
		};
	}
	// Сохраняем исправления, пока источник и назначение столбцов прежние.
	function settingsChanged() {
		updateOptions(previewOptions());
		dirty = true;
		attempted = false;
	}
	function input(): StockLoadInput {
		return { options: previewOptions(), rows: mapSource(table!, mapping) };
	}

	return {
		get mode() {
			return mode;
		},
		set mode(value: Mode) {
			if (value === mode) return;
			mode = value;
			if (value === 'paste') schedule();
			else if (file) pick(file);
			else {
				clear();
				sheets = [];
			}
		},
		get text() {
			return text;
		},
		set text(value: string) {
			text = value;
			schedule();
		},
		get file() {
			return file;
		},
		get table() {
			return table;
		},
		get sheets() {
			return sheets;
		},
		get options() {
			return options;
		},
		get sheetName() {
			return sheets[options.sheet ?? 0];
		},
		get mapping() {
			return mapping;
		},
		get count() {
			return count;
		},
		get hasPrice() {
			return hasPrice;
		},
		get catalog() {
			return catalog;
		},
		set catalog(value: boolean) {
			if (value === catalog || (!value && (!stock || !canCreate))) return;
			catalog = value;
			usePrice = !value && stock && hasPrice;
			settingsChanged();
		},
		get stock() {
			return stock;
		},
		set stock(value: boolean) {
			if (value === stock || (!value && !catalog)) return;
			stock = value;
			if (!stock) usePrice = false;
			settingsChanged();
		},
		get supplier() {
			return supplier;
		},
		set supplier(value: string) {
			if (value !== supplier) {
				supplier = value;
				settingsChanged();
			}
		},
		get category() {
			return category;
		},
		set category(value: number | null) {
			category = value;
			settingsChanged();
		},
		get point() {
			return point;
		},
		set point(value: number) {
			point = value;
			settingsChanged();
		},
		get usePrice() {
			return usePrice;
		},
		set usePrice(value: boolean) {
			usePrice = value;
			settingsChanged();
		},
		get dirty() {
			return dirty;
		},
		get reading() {
			return !!reading;
		},
		get missingPoint() {
			return missingPoint;
		},
		get longSupplier() {
			return longSupplier;
		},
		get missingName() {
			return missingName;
		},
		get ready() {
			return mode === 'file' ? !!file : !!text.trim();
		},
		get error() {
			if (error) return error;
			if (attempted && missingName) return t.missingName;
			if (attempted && count < 1)
				return 'Добавьте хотя бы одну строку с данными или снимите отметку заголовков.';
			return '';
		},
		get retryable() {
			return !!error && error !== t.readLimit && !!(mode === 'paste' ? text : file);
		},
		pick,
		reread,
		prepare,
		input,
		retry() {
			reread(options);
		},
		setHeader(header: boolean) {
			if (!table) return;
			const next = defaultMapping(table, header);
			for (const index of assigned) {
				const value = mapping.columns[index] ?? null;
				const other = value ? next.columns.indexOf(value) : -1;
				if (other >= 0) next.columns[other] = null;
				next.columns[index] = value;
			}
			remap(next);
		},
		assign(index: number, field: StockLoadField | null) {
			const next = assignColumn(mapping, index, field);
			if (next !== mapping) assigned.add(index);
			remap(next);
		},
		dispose() {
			clear();
			file = undefined;
			text = supplier = '';
			sheets = [];
		}
	};
}
export type LoadSource = ReturnType<typeof createLoadSource>;
