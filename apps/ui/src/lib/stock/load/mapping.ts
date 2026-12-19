import type { StockLoadField } from '$api/StockLoadField';
import type { StockLoadRow } from '$api/StockLoadRow';
import type { StockSourceTable } from '$api/StockSourceTable';
import { normalizeSearch } from '#lib/format/search.js';
import { ru } from '#lib/i18n/ru.js';
import { STOCK_FIELDS } from '../fields.js';

export type ColumnMapping = { header: boolean; columns: (StockLoadField | null)[] };
export const labels: Record<StockLoadField, string> = {
	name: STOCK_FIELDS.name,
	sku: ru.stock.catalog.sku,
	category_path: STOCK_FIELDS.category_id,
	part_type: STOCK_FIELDS.part_type,
	device_type: STOCK_FIELDS.device_type,
	brand: STOCK_FIELDS.brand,
	model: STOCK_FIELDS.model,
	color: STOCK_FIELDS.color,
	price: STOCK_FIELDS.price
};
export const fields = Object.keys(labels) as StockLoadField[];
const headers = new Map<string, StockLoadField>([
	...fields.map((f) => [normalizeSearch(labels[f]), f] as const),
	['название', 'name'],
	['товар', 'name'],
	['код', 'sku'],
	['sku', 'sku'],
	['закупочная цена', 'price']
]);

/** Исходник разрежен. Значение в последней строке тоже может добавить столбец. */
export function defaultMapping(table: StockSourceTable, hasHeader?: boolean): ColumnMapping {
	let width = 0;
	for (const row of table.rows)
		for (const cell of row.cells) width = Math.max(width, cell.column + 1);
	const columns: ColumnMapping['columns'] = Array(width).fill(null);
	const found = new Map<StockLoadField, number | null>();
	for (const cell of table.rows[0]?.cells ?? []) {
		const key = cell.kind === 'text' ? headers.get(normalizeSearch(cell.text)) : undefined;
		if (key) found.set(key, found.has(key) ? null : cell.column);
	}
	const single = width === 1 && table.options.format === 'paste';
	const header = hasHeader ?? (!single && found.has('name'));
	if (header) {
		for (const [field, column] of found) if (column !== null) columns[column] = field;
	} else if (single) columns[0] = 'name';
	return { header, columns };
}

export function assignColumn(
	mapping: ColumnMapping,
	index: number,
	field: StockLoadField | null
): ColumnMapping {
	if (field && mapping.columns.includes(field)) return mapping;
	return { ...mapping, columns: mapping.columns.with(index, field) };
}

export function columnLabel(index: number): string {
	const letter = String.fromCharCode(65 + (index % 26));
	return index < 26 ? letter : columnLabel(Math.floor(index / 26) - 1) + letter;
}

/** Не меняем числовые данные Excel. Точность, знак валюты и код проверит сервер. */
export function mapSource(table: StockSourceTable, mapping: ColumnMapping): StockLoadRow[] {
	const result: StockLoadRow[] = [];
	for (let i = mapping.header ? 1 : 0; i < table.rows.length; i++) {
		const { source_row, cells } = table.rows[i]!;
		const row: StockLoadRow = { source_row, name: '' };
		for (const { column, text, kind, currency } of cells) {
			const field = mapping.columns[column];
			if (!field) continue;
			if (text) row[field] = text;
			if (kind !== 'text' || currency)
				(row.cells ??= []).push({ field, kind, ...(currency ? { currency } : {}) });
		}
		result.push(row);
	}
	return result;
}

export function replaceCell(row: StockLoadRow, field: StockLoadField, text: string): StockLoadRow {
	const next = { ...row };
	delete next.choice;
	if (text || field === 'name') next[field] = text;
	else delete next[field];
	if (row.cells) {
		next.cells = row.cells.filter((cell) => cell.field !== field);
		if (!next.cells.length) delete next.cells;
	}
	return next;
}
