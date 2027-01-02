import type { ServicePoint } from '$api/ServicePoint';
import type { StockCell } from '$api/StockCell';
import type { StockItem } from '$api/StockItem';
import type { StockPlace } from '$api/StockPlace';
import { listStock } from '#lib/api/stock.js';
import { formatMoney } from '#lib/format/money.js';
import { ru } from '#lib/i18n/ru.js';
import { deviceList } from '#lib/stock/compatibility.js';
import { NO_POINT } from '#lib/stock/map/racks.js';
import { canTransferStock, placeCodes, sameCell } from '#lib/stock/places.js';
import { stockAtPoint } from '#lib/stock/stock-points.js';
import type { StockView } from '#lib/stock/view.js';
import type { RowContext } from './types.js';

type Action = () => unknown;
export type StockSection = 'balance' | 'transfer' | 'history' | 'compatibility' | 'offers';
interface StockActions {
	point: StockView['point'];
	points: readonly ServicePoint[];
	canEdit: boolean;
	catalogSupported: boolean;
	open: (section?: StockSection) => unknown;
	map: (place: StockPlace) => unknown;
	duplicate?: Action;
	label?: Action;
}

function description(item: StockItem) {
	return { 'склад.артикул': String(item.id), 'склад.наименование': item.display_name };
}

export function deletedStockMenu(item: StockItem, open: Action, restore: Action): RowContext {
	return {
		section: 'deleted',
		fields: description(item),
		commands: { open: { run: open }, restore: { run: restore } }
	};
}

export function stockMenu(item: StockItem, actions: StockActions): RowContext {
	const { point, points, canEdit, catalogSupported, open, map, duplicate, label } = actions;
	const local = point === null ? null : stockAtPoint(item, point === NO_POINT ? null : point);
	const places = local?.places ?? item.places;
	const quantity = local?.quantity ?? item.quantity;
	const restock = local?.restock ?? item.needs_restock;
	const adjust = canEdit && !!item.balances;
	const active = typeof point !== 'number' || points.some((p) => p.id === point && !p.archived);
	const hasPoints = points.some((p) => !p.archived);
	const devices = item.compatibility ?? [];
	const locations = places.map((place) => ({ label: place.code, run: () => map(place) }));
	return {
		section: 'stock',
		conditions: [
			...(quantity > 0 ? ['available'] : []),
			...(restock ? ['restock'] : []),
			...(places.length ? ['placed'] : [])
		],
		fields: {
			...description(item),
			'склад.количество': String(quantity),
			'склад.место': placeCodes(places),
			'склад.цена': formatMoney(item.price),
			'склад.порог': String(local?.threshold ?? item.restock_threshold),
			'склад.тип_запчасти': item.part_type,
			'склад.тип_устройства': item.device_type,
			'склад.бренд': item.brand,
			'склад.модель': item.model,
			'склад.цвет': item.color,
			'склад.примечание': item.note,
			'склад.совместимость': deviceList(item.brand || item.model ? [item, ...devices] : devices)
		},
		commands: {
			open: { run: () => open() },
			duplicate: catalogSupported && duplicate && { run: duplicate },
			balance: adjust && active && { run: () => open('balance') },
			transfer: adjust &&
				quantity > 0 &&
				canTransferStock(item, hasPoints) && { run: () => open('transfer') },
			map:
				locations.length === 1
					? { run: locations[0]!.run }
					: locations.length > 1 && { children: locations },
			history: { run: () => open('history') },
			compatibility: !!item.compatibility && { run: () => open('compatibility') },
			offers: catalogSupported && { run: () => open('offers') },
			label: label && { run: label }
		}
	};
}

const contentsKey = 'ячейка.содержимое';
export function cellMenu(
	rackId: number,
	cell: StockCell,
	{ open, put, print }: { open: Action; put?: Action; print: Action }
): RowContext {
	const buyouts = (cell.buyouts ?? []).map(
		(id) => ru.settlement.buyout + ' · ' + ru.reports.orderNumber(id)
	);
	const ref = { rack_id: rackId, shelf: cell.shelf, cell: cell.cell };
	return {
		section: 'cells',
		fields: { 'ячейка.адрес': cell.code, [contentsKey]: buyouts.join('\n') },
		lazy: cell.positions ? [contentsKey] : [],
		async loadFields(_, signal) {
			// Весь состав ячейки, даже если на карте выделены только позиции «Докупить».
			const rows = new Map<number, string>();
			while (rows.size < cell.positions) {
				signal.throwIfAborted();
				const page = await listStock(
					{ place: cell.code, sort: 'id', limit: 500, offset: rows.size },
					signal
				);
				if (page.total !== cell.positions || !page.items.length)
					throw new Error('Состав ячейки изменился');
				for (const item of page.items) {
					const here = item.places.find(
						(place) => sameCell(place, ref) && place.code === cell.code
					);
					if (!here || rows.has(item.id) || rows.size >= cell.positions)
						throw new Error('Состав ячейки изменился');
					rows.set(item.id, ru.stock.places.line(item.display_name, here.quantity));
				}
			}
			return { [contentsKey]: [...rows.values(), ...buyouts].join('\n') };
		},
		commands: { open: { run: open }, put: put && { run: put }, print: { run: print } }
	};
}
