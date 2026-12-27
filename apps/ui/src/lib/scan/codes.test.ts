// @vitest-environment node
import { describe, expect, it, vi } from 'vitest';
import { item } from '#lib/app/fixtures.test-helper.js';
import { resolveScan } from '#lib/app/scan.js';
import { place, rack, stockItem } from '#lib/stock/places.test-helper.js';
import { articleId, destination, moveSources, orderCode } from './codes.js';

describe('Коды этикеток', () => {
	it('по UPC-A и EAN-13 ищет один и тот же заказ, повторы старого кода оставляет на выбор', async () => {
		const byBarcode = vi.fn(async () => [item(7), item(8)]);
		for (const text of ['200000000011', ' 0200000000011 ', 'MW-1']) {
			const scan = orderCode(text);
			expect(await resolveScan(scan, { byBarcode, byNumber: vi.fn() })).toEqual({
				kind: 'choose',
				orders: [item(7), item(8)]
			});
			expect(byBarcode).toHaveBeenLastCalledWith(text.includes('MW') ? 'MW-1' : '200000000011');
		}
		expect(orderCode(' 42 ')).toEqual({ kind: 'order', id: 42 });
	});

	it('для артикула нужен точный положительный номер, без округления или частичного совпадения', () => {
		expect(articleId(' 42 ')).toBe(42);
		for (const code of ['', '0', '001', '-7', '1.2', '1e3', '4-2', 'B-1-2', '9007199254740993']) {
			expect(articleId(code)).toBeNull();
		}
	});

	it('адрес берётся с карты, включая сокращённое имя единственной ячейки', () => {
		const single = rack(3, 'C', 1, 1);
		single.cells[0]!.code = 'C';
		const racks = [rack(1, 'A', 1, 2), rack(2, 'B', 2, 3), single];
		expect(destination(racks, ' a-2 ')?.ref).toEqual({ rack_id: 1, shelf: 1, cell: 2 });
		expect(destination(racks, 'B-2-3')?.ref).toEqual({ rack_id: 2, shelf: 2, cell: 3 });
		expect(destination(racks, 'C')?.ref).toEqual({ rack_id: 3, shelf: 1, cell: 1 });
		for (const code of ['A', 'B-2', 'A-3', 'C-1', 'C-1-1', 'B-2-30'])
			expect(destination(racks, code)).toBeNull();
		expect(destination([...racks, rack(4, 'A', 1, 3)], 'A-1')).toBeNull();
	});

	it('исключает пустые источники и место назначения', () => {
		const to = { rack_id: 2, shelf: 2, cell: 4 };
		const from = place('B-2-1', 1, 2, 2, 1);
		expect(moveSources(stockItem({ unplaced: 2, places: [place('B-2-4', 2), from] }), to)).toEqual([
			{ from: null, point: 0, available: 2 },
			{ from, available: 1 }
		]);
		expect(moveSources(stockItem({ quantity: 0, unplaced: 0 }), to)).toEqual([]);
		expect(moveSources(stockItem({ unplaced: 0, places: [place('B-2-4', 5)] }), to)).toEqual([]);
	});
});
