import { describe, expect, it } from 'vitest';
import {
	withStockQuery,
	DEFAULT_STOCK_SORT,
	openStockCell,
	openStockItemId,
	stockMapQuery,
	stockItemHref,
	stockSearch,
	stockViewFromSearch,
	stockViewToQuery,
	stockViewToSearch,
	type StockView
} from './view.js';

const fromSearch = (s: string) => stockViewFromSearch(new URLSearchParams(s));
const plain: StockView = {
	category: null,
	availability: null,
	query: '',
	sort: { ...DEFAULT_STOCK_SORT },
	restock: false,
	asText: false,
	map: false,
	deleted: false,
	point: null
};

describe('stock view in the address', () => {
	it('поиск удалённых позиций сохраняет запрос и не ищет по бывшему месту', () => {
		const v = fromSearch('q=A&view=deleted');
		expect(v).toMatchObject({ query: 'A', deleted: true, map: false });
		expect(stockViewToSearch(v)).toBe('q=A&view=deleted');
		expect(stockViewToQuery(v)).toMatchObject({ query: 'A', deleted: true, as_text: true });
	});
	it('the default view is an empty address: by name, A to Z, everything', () => {
		expect(DEFAULT_STOCK_SORT).toEqual({ columnId: 'name', descending: false });
		expect(stockViewToSearch(plain)).toBe('');
		expect(fromSearch('')).toEqual(plain);
	});

	it('goes there and back: restock, q, sort, desc', () => {
		const views: StockView[] = [
			{ ...plain, query: 'дисплей', sort: { columnId: 'price', descending: true }, restock: true },
			{ ...plain, sort: { columnId: 'quantity', descending: false } },
			{ ...plain, query: 'a,b', sort: { columnId: 'name', descending: true } },
			{ ...plain, sort: { columnId: 'id', descending: false }, restock: true },
			{ ...plain, query: 'b-2', asText: true }
		];
		for (const v of views) expect(fromSearch(stockViewToSearch(v))).toEqual(v);
		expect(
			stockViewToSearch({
				...plain,
				query: 'дисплей',
				sort: { columnId: 'price', descending: true },
				restock: true
			})
		).toBe('q=%D0%B4%D0%B8%D1%81%D0%BF%D0%BB%D0%B5%D0%B9&sort=price&desc=1&restock=1');
		expect(fromSearch('restock=1&q=дисплей&sort=price&desc=1')).toEqual({
			category: null,
			availability: null,
			asText: false,
			query: 'дисплей',
			sort: { columnId: 'price', descending: true },
			restock: true,
			map: false,
			deleted: false,
			point: null
		});
	});

	it('anything it does not know falls back to the default', () => {
		expect(fromSearch('sort=restock&desc=x&restock=yes')).toEqual(plain);
		expect(fromSearch('sort=price')).toEqual({
			...plain,
			sort: { columnId: 'price', descending: false }
		});
	});

	it('?item= opens a position and stays beside the view', () => {
		expect(openStockItemId(new URLSearchParams('item=12&q=x'))).toBe(12);
		expect(openStockItemId(new URLSearchParams('item=0'))).toBeNull();
		expect(openStockItemId(new URLSearchParams('item=abc'))).toBeNull();
		expect(openStockItemId(new URLSearchParams(''))).toBeNull();
		expect(stockSearch(plain, 12)).toBe('item=12');
		expect(stockSearch(plain, null)).toBe('');
		const v = { ...plain, restock: true };
		expect(stockSearch(v, 12)).toBe('restock=1&item=12');
		expect(stockItemHref(12)).toBe('stock?item=12');
	});

	it('text=1 turns the place code off: it goes there and back and asks the server as text', () => {
		const v = { ...plain, query: 'b-2', asText: true };
		expect(stockViewToSearch(v)).toBe('q=b-2&text=1');
		expect(fromSearch('q=b-2&text=1').asText).toBe(true);
		expect(fromSearch('q=b-2').asText).toBe(false);
		expect(stockViewToSearch(plain)).not.toContain('text');
		expect(stockViewToQuery(v)).toMatchObject({ query: 'b-2', as_text: true });
		expect(stockViewToQuery(plain)).not.toHaveProperty('as_text', true);
	});

	it('a new text from the field lets «Искать как текст» go; the rest of the view stays', () => {
		const v = { ...plain, query: 'b-2', asText: true, restock: true, point: 3 };
		const next = withStockQuery(v, 'b-2-4');
		expect(stockViewToSearch(next)).toBe('q=b-2-4&restock=1&point=3');
		expect(stockViewToSearch(withStockQuery(v, ''))).toBe('restock=1&point=3');
	});

	it('asks the server: trimmed text, the sort field, «Докупить»', () => {
		expect(stockViewToQuery(plain)).toEqual({
			query: undefined,
			restock: undefined,
			sort: 'name',
			descending: false
		});
		expect(stockViewToQuery({ ...plain, restock: true })).toEqual({
			restock: true,
			sort: 'name',
			descending: false
		});
		expect(
			stockViewToQuery({
				...plain,
				query: '  экран ',
				sort: { columnId: 'quantity', descending: true }
			})
		).toEqual({ query: 'экран', sort: 'quantity', descending: true });
	});
});

describe('Фильтр по точке', () => {
	it('передаёт одну точку в запросы списка и карты вместе с категорией и поиском', () => {
		const view = fromSearch('point=2&category=4&restock=1&q=AUO');
		const expected = { service_point_id: 2, category_id: 4, restock: true, query: 'AUO' };
		expect(stockViewToQuery(view)).toMatchObject(expected);
		expect(stockMapQuery({ ...view, map: true })).toMatchObject(expected);
	});

	it('отличает общий склад, без точки и без ячейки, не фильтрует архив по точке', () => {
		const view = fromSearch('point=none&availability=unplaced');
		expect(stockViewToQuery(view)).toMatchObject({ service_point_id: 0, unplaced_only: true });
		expect(stockMapQuery({ ...view, map: true })).toMatchObject({ service_point_id: 0 });
		expect(stockViewToQuery(plain).service_point_id).toBeUndefined();
		expect(stockViewToQuery(fromSearch('point=3&view=deleted')).service_point_id).toBeUndefined();
	});
});

describe('the map in the address', () => {
	it('the list is the default view: no parameters', () => {
		expect(fromSearch('').map).toBe(false);
		expect(stockViewToSearch(plain)).toBe('');
	});

	it('goes there and back: view=map, point=5, point=none', () => {
		const map = { ...plain, map: true };
		expect(stockViewToSearch(map)).toBe('view=map');
		expect(fromSearch('view=map')).toEqual(map);
		expect(fromSearch('view=map&point=5')).toEqual({ ...map, point: 5 });
		expect(stockViewToSearch({ ...map, point: 5 })).toBe('view=map&point=5');
		expect(fromSearch('view=map&point=none')).toEqual({ ...map, point: 'none' });
		expect(stockViewToSearch({ ...map, point: 'none' })).toBe('view=map&point=none');
	});

	it('takes any other value of view and rubbish in point for the defaults', () => {
		expect(fromSearch('view=list&point=x').map).toBe(false);
		expect(fromSearch('view=map&point=0').point).toBeNull();
		expect(fromSearch('view=map&point=x').point).toBeNull();
	});

	it('keeps the open cell beside the open position', () => {
		const map = { ...plain, map: true };
		expect(openStockCell(new URLSearchParams('cell=3.2.4'))).toEqual({
			rack_id: 3,
			shelf: 2,
			cell: 4
		});
		expect(openStockCell(new URLSearchParams('cell=oops'))).toBeNull();
		expect(stockSearch(map, null, '3.2.4')).toBe('view=map&cell=3.2.4');
		expect(stockSearch(map, 7, '3.2.4')).toBe('view=map&item=7&cell=3.2.4');
		expect(stockSearch(plain, null, '3.2.4')).toBe('cell=3.2.4');
	});
});
describe('категория и наличие в адресе склада', () => {
	it('повторяет фильтр с потомками и поиском на карте и в списке', () => {
		const view = fromSearch('category=29&view=map&q=BOE&restock=1');
		expect(view.category).toBe(29);
		expect(fromSearch(stockViewToSearch(view))).toEqual(view);
		expect(stockViewToQuery(view)).toMatchObject({ category_id: 29, query: 'BOE', restock: true });
	});
	it('отделяет свободные позиции от всех и от отсутствия ячейки', () => {
		const view = fromSearch('category=none&availability=unplaced');
		expect(view.category).toBe(0);
		expect(stockViewToQuery(view)).toMatchObject({ uncategorized: true, unplaced_only: true });
		expect(stockViewToQuery(fromSearch('availability=empty'))).toMatchObject({
			out_of_stock: true
		});
		expect(fromSearch(stockViewToSearch(view))).toEqual(view);
		expect(fromSearch('category=-1&availability=any')).toEqual(plain);
		expect(fromSearch('view=deleted&category=29&availability=empty')).toEqual({
			...plain,
			deleted: true
		});
	});
});
