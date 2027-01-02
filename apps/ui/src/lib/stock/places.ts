// «Где лежит» (plan 8.6): the words and lists the place blocks share — codes of places, the cells to choose
// from, and what a refused quantity says.
import type { ServicePoint } from '$api/ServicePoint';
import type { StockBalance } from '$api/StockBalance';
import type { StockCellRef } from '$api/StockCellRef';
import type { StockItem } from '$api/StockItem';
import type { StockPlace } from '$api/StockPlace';
import type { StockRack } from '$api/StockRack';
import { ru } from '#lib/i18n/ru.js';

/** У старого остатка и у шкафа без привязки нет точки. В командах её обозначает ноль. */
export function pointName(points: readonly ServicePoint[], id: number | null | undefined): string {
	if (!id) return 'Точка не указана';
	const point = points.find((p) => p.id === id);
	if (!point) return `№ ${id}`;
	return point.archived ? ru.order.pointArchived(point.name) : point.name;
}

/** На прежнем сервере остаток без ячейки не был разбит по точкам. */
export function balanceRows(item: StockItem): StockBalance[] {
	if (item.balances?.length) return item.balances;
	if (item.quantity === 0) return [];
	return [
		{
			service_point_id: null,
			quantity: item.quantity,
			unplaced: item.unplaced,
			restock_threshold: null
		}
	];
}

/** Неразложенный остаток без точки распределяют через «Указать точку». */
export function canTransferStock(item: StockItem, hasPoints: boolean) {
	const rows = balanceRows(item);
	return (
		item.quantity > 0 &&
		(hasPoints || rows.some((row) => row.service_point_id)) &&
		rows.some(
			(row) => (row.service_point_id !== null && row.quantity > 0) || row.quantity > row.unplaced
		)
	);
}

/** Сервер отдаёт ячейки в порядке снятия. Свободный остаток вычитается до обращения к ним. */
export function reducedCells(item: StockItem, point: number, removed: number): string {
	const lines: string[] = [];
	for (const place of item.places) {
		if (removed <= 0) break;
		if ((place.service_point_id ?? 0) !== point) continue;
		const take = Math.min(removed, place.quantity);
		lines.push(ru.stock.places.line(place.code, take));
		removed -= take;
	}
	return lines.join(', ');
}

export function unplacedSources(item: StockItem) {
	const rows = balanceRows(item);
	return rows
		.filter((row) => row.unplaced > 0)
		.map((row) => ({
			// Даже единственный остаток мог перейти на другую точку после открытия карточки.
			point: row.service_point_id ?? (item.balances ? 0 : undefined),
			available: row.unplaced
		}));
}

/** The codes of the places, as the list and the pick dialog show them: «B-2-4, A-1». */
export const placeCodes = (places: readonly Pick<StockPlace, 'code'>[]): string =>
	places.map((p) => p.code).join(', ');

export interface CellOption {
	/** The code of the cell: what the field shows and the user types. */
	value: string;
	ref: StockCellRef;
	pointId?: number;
	hint?: string;
}

/** Every cell of every rack, in the order of the racks: what «Ячейка» offers. */
export function cellOptions(
	racks: readonly StockRack[],
	points?: readonly ServicePoint[]
): CellOption[] {
	return racks.flatMap((r) =>
		r.cells.map((c) => ({
			value: c.code,
			ref: { rack_id: r.id, shelf: c.shelf, cell: c.cell },
			...(r.service_point_id
				? {
						pointId: r.service_point_id,
						hint: points ? pointName(points, r.service_point_id) : undefined
					}
				: {})
		}))
	);
}

export const sameCell = (a: StockCellRef, b: StockCellRef): boolean =>
	a.rack_id === b.rack_id && a.shelf === b.shelf && a.cell === b.cell;

/** The cell a place lies in. */
export const cellOf = (p: StockPlace): StockCellRef => ({
	rack_id: p.rack_id,
	shelf: p.shelf,
	cell: p.cell
});

/**
 * Why a quantity was refused (`places_exceed`), by the position as the server has it now: the server only
 * says that there is not so much, the screen says how much there is.
 */
export function exceedText(item: Pick<StockItem, 'unplaced'>, from?: StockPlace): string {
	const t = ru.stock.places;
	return from ? t.exceedCell(from.code, from.quantity) : t.exceedUnplaced(item.unplaced);
}
