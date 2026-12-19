import type { StockLoadChoice } from '$api/StockLoadChoice';
import type { StockLoadInput } from '$api/StockLoadInput';
import type { StockLoadPreview } from '$api/StockLoadPreview';
import type { StockLoadReview } from '$api/StockLoadReview';
import type { StockSourceOptions } from '$api/StockSourceOptions';
import type { StockSourceTable } from '$api/StockSourceTable';

export function table(
	lines: string[][],
	options: StockSourceOptions = { format: 'paste' }
): StockSourceTable {
	return {
		options,
		sheets: options.format === 'xlsx' ? ['Декабрь', 'Январь'] : [],
		empty_rows: 0,
		rows: lines.map((line, i) => ({
			source_row: i + 1,
			cells: line.map((text, column) => ({ text, column, kind: 'text' }))
		}))
	};
}

export const both: StockLoadInput['options'] = {
	catalog: true,
	stock: true,
	supplier: 'Вектор',
	use_price: false
};
export const insert: StockLoadChoice = { offer: 'insert', stock: 'skip', category: 'none' };
export const create: StockLoadChoice = { ...insert, stock: 'create' };
export const free = { id: 55, version: 8, link: { kind: 'free' } } as const;

export function ready(source_row: number, extra: Partial<StockLoadReview> = {}): StockLoadReview {
	return {
		source_row,
		status: 'ready',
		choice: insert,
		token: 'проверено-' + source_row,
		allowed: ['insert'],
		...extra
	};
}

export function preview(...rows: StockLoadReview[]): StockLoadPreview {
	return {
		rows,
		pending_import_id: null,
		currency: '₽',
		summary: {
			selected: rows.filter((r) => r.choice).length,
			skipped: rows.filter((r) => !r.choice).length,
			insert_offers: rows.filter((r) => r.choice?.offer === 'insert').length,
			update_offers: rows.filter((r) => typeof r.choice?.offer === 'object').length,
			create_items: rows.filter(
				(r) => r.choice?.stock === 'create' || r.choice?.stock === 'create_separate'
			).length,
			link_existing: rows.filter((r) => typeof r.choice?.stock === 'object').length,
			empty: rows.filter((r) => r.status === 'empty').length
		}
	};
}
