// @vitest-environment node
import { beforeEach, expect, it, vi } from 'vitest';
import { listStock } from '#lib/api/stock.js';
import { POINTS } from '#lib/app/fixtures.test-helper.js';
import { stockItem, rack, place } from '#lib/stock/places.test-helper.js';
import { defaults } from './catalog.js';
import { resolveMenu } from './model.js';
import { cellMenu, stockMenu } from './stock.js';
import { forPurchase, renderTemplate } from './templates.js';

vi.mock('#lib/api/stock.js', () => ({ listStock: vi.fn() }));
beforeEach(() => {
	vi.clearAllMocks();
});

const first = { ...place('A-1', 1, 1, 1, 1), service_point_id: 1 };
const second = { ...place('B-2-4', 2), service_point_id: 2 };
const item = stockItem({
	price: 0,
	unplaced: 2,
	compatibility: [{ brand: 'Apple', model: 'iPhone 12 Pro' }],
	places: [first, second],
	balances: [
		{ service_point_id: 1, quantity: 1, unplaced: 0, restock_threshold: 2 },
		{ service_point_id: 2, quantity: 4, unplaced: 2, restock_threshold: 0 }
	]
});
const actions = {
	point: 1,
	points: POINTS,
	canEdit: true,
	catalogSupported: true,
	open: vi.fn(),
	map: vi.fn(),
	duplicate: vi.fn()
};

it('поля и условия склада соответствуют остатку на выбранной точке, переход ведёт в её ячейку', () => {
	const menu = stockMenu(item, actions);
	expect(menu.fields).toMatchObject({
		'склад.количество': '1',
		'склад.порог': '2',
		'склад.место': 'A-1',
		'склад.цена': '0 ₽'
	});
	expect(renderTemplate(forPurchase.template, menu.fields)).toBe(
		'Дисплей iPhone\nАртикул — 7\nApple iPhone 12, Apple iPhone 12 Pro'
	);
	expect(menu.conditions).toEqual(expect.arrayContaining(['available', 'restock', 'placed']));
	if (menu.commands.map) menu.commands.map.run?.();
	expect(actions.map).toHaveBeenCalledExactlyOnceWith(first);
	expect(menu.commands.transfer).toBeTruthy();
	const all = stockMenu(item, { ...actions, point: null });
	expect(all.fields['склад.место']).toBe('A-1, B-2-4');
	if (all.commands.map) all.commands.map.children?.[1]?.run?.();
	expect(actions.map).toHaveBeenLastCalledWith(second);
	const empty = stockMenu(item, { ...actions, point: 'none' });
	expect(empty.commands.map).toBeFalsy();
	expect(empty.commands.transfer).toBeFalsy();
	expect(empty.conditions).toEqual(['restock']);
	expect(empty.fields['склад.количество']).toBe('0');
});

it('меню учитывает права, поддержку справочника и наличие остатка для перемещения', () => {
	const menu = stockMenu(item, { ...actions, canEdit: false, catalogSupported: false });
	const visible = resolveMenu(menu, defaults.stock, { copy: vi.fn() }).map((entry) => entry.label);
	expect(visible).toContain('История движения');
	for (const command of ['duplicate', 'balance', 'transfer', 'offers', 'label']) {
		expect(menu.commands[command]).toBeFalsy();
	}
	const noPlace = stockMenu(stockItem(), { ...actions, point: null });
	expect(noPlace.commands.balance).toBeTruthy();
	expect(noPlace.commands.transfer).toBeFalsy();
	expect(noPlace.commands.map).toBeFalsy();
	const archived = stockMenu(item, { ...actions, point: 2 });
	expect(archived.commands.balance).toBeFalsy();
	expect(archived.commands.transfer).toBeTruthy();
});

const cell = { ...rack(2, 'B', 2, 4).cells[7]!, positions: 2, buyouts: [42] };
const here = stockItem({ places: [place('B-2-4', 3)], unplaced: 2 });
const cellActions = { open: vi.fn(), print: vi.fn() };
const read = vi.mocked(listStock);

it('читает содержимое ячейки только по запросу, со всеми страницами, местным количеством и выкупом', async () => {
	const menu = cellMenu(2, cell, cellActions);
	expect(read).not.toHaveBeenCalled();
	expect(menu.fields['ячейка.адрес']).toBe('B-2-4');
	const next = stockItem({
		id: 8,
		display_name: 'Кабель',
		places: [place('B-2-4', 1)],
		unplaced: 4
	});
	read
		.mockResolvedValueOnce({ items: [here], total: 2, place: 'B-2-4' })
		.mockResolvedValueOnce({ items: [next], total: 2, place: 'B-2-4' });
	const { signal } = new AbortController();
	const data = await menu.loadFields!(['ячейка.содержимое'], signal);
	expect(read).toHaveBeenLastCalledWith(
		expect.objectContaining({ place: 'B-2-4', offset: 1 }),
		signal
	);
	expect(data['ячейка.содержимое']).toBe('Дисплей iPhone · 3 шт.\nКабель · 1 шт.\nВыкуп · № 42');
});

it.each([
	{ items: [], total: 2 },
	{ items: [here], total: 1 },
	{ items: [here, here], total: 2 },
	{ items: [stockItem({ places: [place('B-2-4', 1, 9)] })], total: 2 }
])('не копирует неполное содержимое и позиции чужой ячейки, вариант %#', async (page) => {
	const menu = cellMenu(2, cell, cellActions);
	read.mockResolvedValueOnce({ ...page, place: 'B-2-4' });
	await expect(
		menu.loadFields!(['ячейка.содержимое'], new AbortController().signal)
	).rejects.toThrow();
});
