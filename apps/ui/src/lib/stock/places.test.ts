// @vitest-environment node
import { describe, expect, it } from 'vitest';
import type { StockItem } from '$api/StockItem';
import { POINTS } from '#lib/app/fixtures.test-helper.js';
import { place, rack, stockItem } from './places.test-helper.js';
import { cellOptions, exceedText, placeCodes, pointName, unplacedSources } from './places.js';

it('передаёт явный источник без точки, даже если на других точках нет свободных деталей', () => {
	const item = stockItem({
		places: [{ ...place('B-2-4', 3), service_point_id: 1 }],
		unplaced: 2,
		balances: [
			{ service_point_id: 1, quantity: 3, unplaced: 0, restock_threshold: null },
			{ service_point_id: null, quantity: 2, unplaced: 2, restock_threshold: null }
		]
	});
	expect(unplacedSources(item)).toEqual([{ point: 0, available: 2 }]);
});

it('отличает остатки без точки от архивной и ещё не загруженной точки', () => {
	expect(pointName(POINTS, null)).toBe('Точка не указана');
	expect(pointName(POINTS, 0)).toBe('Точка не указана');
	expect(pointName(POINTS, 1)).toBe('Центр');
	expect(pointName(POINTS, 2)).toBe('Склад (в архиве)');
	expect(pointName(POINTS, 77)).toBe('№ 77');
});

describe('placeCodes', () => {
	it('joins the codes of the places', () => {
		expect(placeCodes([place('B-2-4', 3), place('A-1', 1, 1, 1, 1)])).toBe('B-2-4, A-1');
		expect(placeCodes([])).toBe('');
	});
});

describe('cellOptions', () => {
	it('lists every cell in the order of the racks, with its reference', () => {
		const options = cellOptions([rack(1, 'A', 1, 2), rack(2, 'B', 2, 1)]);
		expect(options.map((o) => o.value)).toEqual(['A-1', 'A-2', 'B-1-1', 'B-2-1']);
		expect(options[1]).toEqual({ value: 'A-2', ref: { rack_id: 1, shelf: 1, cell: 2 } });
		expect(options[3]!.ref).toEqual({ rack_id: 2, shelf: 2, cell: 1 });
	});
});

describe('exceedText', () => {
	const item = { unplaced: 1, places: [place('B-2-4', 2)] } as unknown as StockItem;
	it('says how much is unplaced', () => {
		expect(exceedText(item)).toBe('Столько нет — не разложено 1 шт.');
	});
	it('says how much lies in the cell', () => {
		expect(exceedText(item, item.places[0])).toBe('Столько нет — в ячейке B-2-4 лежит 2 шт.');
	});
});
