// @vitest-environment node
import { describe, expect, it } from 'vitest';
import {
	bookQuery,
	viewFromSearch,
	viewToSearch,
	cashAccess,
	paymentPoint,
	methodClosing
} from './view.js';

describe('Касса мастерской', () => {
	const today = '2026-12-17';
	it('адрес хранит пробелы, запрос убирает их по краям', () => {
		const view = viewFromSearch(new URLSearchParams({ q: 'иван ' }), null);
		expect(view.search).toBe('иван ');
		expect(new URLSearchParams(viewToSearch(view)).get('q')).toBe('иван ');
		expect(bookQuery(view, today).search).toBe('иван');
		expect(bookQuery({ ...view, search: '   ' }, today)).not.toHaveProperty('search');
	});
	it('берёт месяц и точку рабочего места, различает сеть и кассу без точки', () => {
		const read = (s: string) => viewFromSearch(new URLSearchParams(s), 7);
		expect(bookQuery(read(''), today)).toEqual({ from: '2026-12-01', to: today, point_id: 7 });
		expect(bookQuery(read('p=all&period=week'), today)).toEqual({ from: '2026-12-14', to: today });
		expect(bookQuery(read('p=0&period=today'), today)).toEqual({
			from: today,
			to: today,
			point_id: 0
		});
		expect(read(viewToSearch(read('p=all'))).point).toBeNull();
		expect(read('p=-1&period=broken').point).toBe(7);
		expect(read('p=-1&period=broken').period).toBe('month');
	});
	it('сохраняет детализацию, в том числе отсутствие статьи, и фильтрует некорректные поля', () => {
		const read = (s: string) => viewFromSearch(new URLSearchParams(s), null);
		const v = read(
			'period=custom&from=2026-12-03&to=2026-12-09&method=unknown&kind=expense&q=Матрица&employee=Саша&category=&p=0'
		);
		expect(read(viewToSearch(v))).toEqual(v);
		expect(bookQuery(v, today)).toEqual({
			from: '2026-12-03',
			to: '2026-12-09',
			method: 'unknown',
			kind: 'expense',
			search: 'Матрица',
			employee: 'Саша',
			category: '',
			point_id: 0
		});
		expect(bookQuery(read('period=all&kind=bad&method=none'), today)).toEqual({});
		const legacy = new URLSearchParams('period=all&kind=legacy_adjustment');
		expect(bookQuery(viewFromSearch(legacy, null, true), today)).toEqual({
			kind: 'legacy_adjustment'
		});
		expect(bookQuery(viewFromSearch(legacy, null, false), today)).toEqual({});
	});
	it('выбор из разбивки не фильтрует остальные разбивки', () => {
		const v = viewFromSearch(new URLSearchParams('tab=by_method&q=пример&kind=income'), null);
		expect(bookQuery(v, today)).toEqual({ from: '2026-12-01', to: today });
		expect(viewFromSearch(new URLSearchParams(viewToSearch(v)), null).tab).toBe('by_method');
	});
	it('разделяет права на выдачу, просмотр, управление и выгрузку', () => {
		expect(cashAccess(['cash', 'cash_manage', 'data_export'], true).view).toBe(false);
		expect(cashAccess(['cash', 'cash_view', 'cash_manage'], false).view).toBe(false);
		expect(cashAccess(['cash', 'cash_view'], true)).toEqual({
			view: true,
			income: true,
			manage: false,
			refund: false,
			export: false
		});
		expect(cashAccess(['cash_view', 'cash_manage', 'data_export'], true)).toEqual({
			view: true,
			income: false,
			manage: true,
			refund: false,
			export: true
		});
		expect(cashAccess(['cash_view', 'cash_manage', 'cash'], true).refund).toBe(true);
	});
	it('старому серверу не уходит новое поле, выбор без точки передаёт 0', () => {
		expect(paymentPoint(false, 3)).toEqual({});
		expect(paymentPoint(true, null)).toEqual({});
		expect(paymentPoint(true, 0)).toEqual({ payment_point_id: 0 });
		expect(paymentPoint(true, 5)).toEqual({ payment_point_id: 5 });
	});
	it('не включает безналичные и неизвестные суммы в наличные', () => {
		const group = (key: string, closing: number) => ({
			key,
			label: key,
			totals: { opening: 0, income: 0, expense: 0, adjustment: 0, transfer: 0, closing }
		});
		expect(methodClosing([group('card', 10000), group('unknown', 20000)], 'cash')).toBe(0);
		expect(methodClosing([group('cash', -500), group('unknown', 400)], 'cash')).toBe(-500);
	});
});
