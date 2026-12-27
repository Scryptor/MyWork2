// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { POINTS } from '#lib/app/fixtures.test-helper.js';
import { stockItem, place } from './places.test-helper.js';
import { stockAtPoint, stockInView } from './stock-points.js';

const first = { ...place('A-1', 1), service_point_id: 1 };
const second = { ...place('B-1', 3), service_point_id: 2 };
const split = stockItem({
	quantity: 10,
	unplaced: 6,
	restock_threshold: 4,
	places: [first, second],
	balances: [
		{ service_point_id: 1, quantity: 3, unplaced: 2, restock_threshold: 0 },
		{ service_point_id: 2, quantity: 5, unplaced: 2, restock_threshold: 6 },
		{ service_point_id: null, quantity: 2, unplaced: 2, restock_threshold: null }
	]
});
describe('Остатки в списке склада', () => {
	it('показывает местный остаток и свой порог, в том числе нулевой', () => {
		expect(stockAtPoint(split, 1)).toMatchObject({
			quantity: 3,
			unplaced: 2,
			places: [first],
			threshold: 0,
			restock: false
		});
		expect(stockAtPoint(split, 2)).toMatchObject({
			quantity: 5,
			unplaced: 2,
			places: [second],
			threshold: 6,
			restock: true
		});
		expect(stockAtPoint(split, null)).toMatchObject({
			quantity: 2,
			unplaced: 2,
			places: [],
			threshold: 4,
			restock: true
		});
	});
	it('подписывает остаток без ячейки именем точки и поясняет остатки в других точках', () => {
		const simple = stockItem({
			quantity: 2,
			unplaced: 2,
			balances: [{ service_point_id: 1, quantity: 2, unplaced: 2, restock_threshold: null }]
		});
		expect(stockInView(simple, null, POINTS).place).toBe('Центр');
		expect(stockInView(simple, 1, POINTS).place).toBe('Без ячейки');
		expect(stockInView(simple, 2, POINTS)).toMatchObject({ quantity: 0, elsewhere: 2 });
		const subset = stockInView(split, 1, POINTS);
		expect(subset).toMatchObject({ quantity: 3, elsewhere: 7, place: 'A-1' });
		expect(subset.details).toContain('Склад (в архиве)');
		expect(subset.details).toContain('5 шт.');
		expect(stockInView(split, 'none', POINTS)).toMatchObject({ quantity: 2, place: 'Без ячейки' });
	});
	it('в общем списке группирует точки и сохраняет код ячейки без привязки', () => {
		const summary = stockInView(split, null, POINTS);
		expect(summary).toMatchObject({ quantity: 10, elsewhere: 0, restock: false });
		expect(summary.details).toContain('Центр');
		expect(summary.details).toContain('A-1');
		const legacy = stockItem({
			places: [place('C-1', 2)],
			balances: [{ service_point_id: null, quantity: 5, unplaced: 3, restock_threshold: null }]
		});
		expect(stockInView(legacy, null, POINTS).place).toBe('C-1');
	});
});

it('остаток старой карточки без разбивки доступен только в группе без точки', () => {
	const old = stockItem({ quantity: 5, unplaced: 2, balances: [], places: [place('B-1', 3)] });
	expect(stockInView(old, 'none', POINTS)).toMatchObject({
		quantity: 5,
		elsewhere: 0,
		place: 'B-1'
	});
	expect(stockInView(old, 1, POINTS)).toMatchObject({ quantity: 0, elsewhere: 5, place: '' });
});
