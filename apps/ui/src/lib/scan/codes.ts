import type { StockCellRef } from '$api/StockCellRef';
import type { StockItem } from '$api/StockItem';
import type { StockPlace } from '$api/StockPlace';
import type { StockRack } from '$api/StockRack';
import { classifyScan, type ScanResult } from '#lib/design/scanner.js';
import { cellOptions, sameCell, unplacedSources, type CellOption } from '#lib/stock/places.js';

/** У старого заказа в Code 128 может быть произвольный код. В режиме «Заказ» ищем его точно. */
export function orderCode(text: string): ScanResult {
	const scan = classifyScan(text.trim());
	return scan.kind === 'text' ? { kind: 'barcode', value: scan.value } : scan;
}

export function articleId(text: string): number | null {
	const code = text.trim();
	return /^[1-9]\d*$/.test(code) && Number.isSafeInteger(Number(code)) ? Number(code) : null;
}

/** У шкафа без номера ячейки есть однозначное место только при сетке 1 × 1. */
export function destination(racks: StockRack[], text: string): CellOption | null {
	const code = text.trim().toUpperCase();
	const matches = cellOptions(racks).filter((option) => option.value === code);
	return matches.length === 1 ? matches[0]! : null;
}

export interface MoveSource {
	from: StockPlace | null;
	point?: number;
	available: number;
}

export function moveSources(item: StockItem, to: StockCellRef): MoveSource[] {
	const sources: MoveSource[] = [];
	for (const source of unplacedSources(item)) sources.push({ from: null, ...source });
	for (const from of item.places) {
		if (from.quantity > 0 && !sameCell(from, to)) sources.push({ from, available: from.quantity });
	}
	return sources;
}
