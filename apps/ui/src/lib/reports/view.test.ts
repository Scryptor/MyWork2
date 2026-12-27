// @vitest-environment node
import { describe, expect, it } from 'vitest';
import {
	handoffQuery,
	stockQuery,
	movesQuery,
	pointQuery,
	reportQuery,
	reportViewFromSearch,
	reportViewToSearch,
	type ReportView
} from './view.js';

const fromSearch = (s: string) => reportViewFromSearch(new URLSearchParams(s));
const plain: ReportView = {
	tab: 'orders',
	period: 'month',
	from: null,
	to: null,
	groupBy: 'master'
};

describe('report view in the address', () => {
	it('the default view is an empty address', () => {
		expect(reportViewToSearch(plain)).toBe('');
		expect(fromSearch('')).toEqual(plain);
	});

	it('goes there and back', () => {
		const search = 'period=custom&from=2026-11-01&to=2026-11-30&by=source&p=3&b=Apple';
		const view = fromSearch(search);
		expect(view).toEqual({
			...plain,
			period: 'custom',
			from: '2026-11-01',
			to: '2026-11-30',
			groupBy: 'source',
			servicePointId: 3,
			brand: 'Apple'
		});
		expect(reportViewToSearch(view)).toBe(search);
	});

	it.each(['yesterday', 'last_7', 'last_30'] as const)(
		'keeps %s relative in links on either tab',
		(period) => {
			for (const tab of ['orders', 'moves', 'receipts'] as const) {
				const view = { ...plain, tab, period, servicePointId: 3 };
				const query = reportViewToSearch(view);
				expect(query).toContain(`period=${period}`);
				expect(query).not.toContain('from=');
				expect(fromSearch(query)).toEqual(view);
			}
		}
	);

	it('recalculates the same saved rolling period on a later enterprise day in both reports', () => {
		const view = fromSearch('period=last_7&p=8');
		for (const query of [reportQuery, movesQuery]) {
			expect(query(view, '2026-01-02')).toMatchObject({
				from: '2025-12-27',
				to: '2026-01-02',
				service_point_id: 8
			});
			expect(query(view, '2026-01-03')).toMatchObject({
				from: '2025-12-28',
				to: '2026-01-03',
				service_point_id: 8
			});
		}
	});

	it('every filter and the other tab survive the trip', () => {
		const search = 'tab=moves&period=all&by=type&m=7&p=2&t=%D0%A1%D0%BC%D0%B0%D1%80%D1%82&s=%D0%90';
		expect(reportViewToSearch(fromSearch(search))).toBe(search);
		expect(fromSearch(search).tab).toBe('moves');
	});

	it('«Свой период» without days stays custom with no days', () => {
		const view = fromSearch('?period=custom');
		expect(view).toEqual({ ...plain, period: 'custom' });
		expect(reportViewToSearch(view)).toBe('period=custom');
	});

	it('days of a quick period are not kept', () => {
		expect(fromSearch('period=week&from=2026-11-01&to=2026-11-30')).toEqual({
			...plain,
			period: 'week'
		});
	});

	it('wrong values fall back to the default', () => {
		expect(fromSearch('by=bad&m=-1&p=0&period=x&tab=orders')).toEqual(plain);
		expect(fromSearch('period=custom&from=2026-13-01&to=nope')).toEqual({
			...plain,
			period: 'custom'
		});
	});
});

describe('reportQuery', () => {
	it('a quick period becomes its days by the local today', () => {
		expect(reportQuery(plain, '2026-11-25')).toEqual({
			from: '2026-11-01',
			to: '2026-11-25',
			group_by: 'master'
		});
	});

	it('«Всё время» has no bounds, custom keeps its own days, the filters go as they are', () => {
		const all = reportQuery(
			{ ...plain, period: 'all', groupBy: 'service_point', masterUserId: 4, brand: 'Apple' },
			'2026-11-25'
		);
		expect(all).toEqual({ group_by: 'service_point', master_user_id: 4, brand: 'Apple' });
		expect('from' in all).toBe(false);
		expect(
			reportQuery({ ...plain, period: 'custom', from: '2026-01-01', to: null }, '2026-11-25')
		).toEqual({ from: '2026-01-01', group_by: 'master' });
	});
});

describe('movesQuery', () => {
	it('has the period and the point only', () => {
		expect(
			movesQuery(
				{ ...plain, tab: 'moves', servicePointId: 3, brand: 'Apple', masterUserId: 2 },
				'2026-11-25'
			)
		).toEqual({ from: '2026-11-01', to: '2026-11-25', service_point_id: 3 });
		expect(movesQuery({ ...plain, period: 'all' }, '2026-11-25')).toEqual({});
	});
});

describe('выбранный столбик', () => {
	it('сохраняет дату в адресе отчёта, проверяет дату и вкладку', () => {
		const search = 'period=all&point=2028-02-01';
		expect(fromSearch(search).point).toBe('2028-02-01');
		expect(reportViewToSearch(fromSearch(search))).toBe(search);
		expect(fromSearch('point=2026-02-30').point).toBeUndefined();
		expect(fromSearch('tab=moves&point=2028-02-01').point).toBeUndefined();
	});
	it('учитывает оба края периода, високосный февраль и фильтры', () => {
		const query = { brand: 'A', from: '2028-01-19', to: '2028-03-08' };
		expect(pointQuery(query, 'month', '2028-01-01')).toEqual({ ...query, to: '2028-01-31' });
		expect(pointQuery(query, 'month', '2028-02-01')).toEqual({
			...query,
			from: '2028-02-01',
			to: '2028-02-29'
		});
		expect(pointQuery(query, 'month', '2028-03-01')).toEqual({ ...query, from: '2028-03-01' });
		expect(pointQuery(query, 'day', '2028-01-20')).toEqual({
			...query,
			from: '2028-01-20',
			to: '2028-01-20'
		});
	});
});

it('keeps the selected debtor in the address only for debts', () => {
	const v = fromSearch('tab=debts&client=27&point=2026-01-03');
	expect(v).toEqual({ ...plain, tab: 'debts', clientId: 27 });
	expect(reportViewToSearch(v)).toBe('tab=debts&client=27');
	expect(reportViewToSearch({ ...v, tab: 'orders' })).toBe('');
	expect(fromSearch('tab=debts&client=0')).toEqual({ ...plain, tab: 'debts' });
});

describe('Приём и выдача', () => {
	it('адрес хранит вид действия, сотрудника, сортировку и страницу только у этой вкладки', () => {
		const view: ReportView = {
			...plain,
			tab: 'handoffs',
			person: 'open',
			side: 'issue',
			handoffSort: { columnId: 'issued', descending: false },
			handoffPage: 3
		};
		expect(fromSearch(reportViewToSearch(view))).toEqual(view);
		expect(reportViewToSearch({ ...view, tab: 'orders' })).toBe('');
		expect(fromSearch('tab=handoffs&person=23&side=intake')).toEqual({
			...plain,
			tab: 'handoffs',
			person: '23',
			side: 'intake'
		});
		expect(fromSearch('tab=handoffs&person=-2&side=other&page=0&sort=amount')).toEqual({
			...plain,
			tab: 'handoffs'
		});
	});
	it('итоги и расшифровка используют границы периода, точку и тип без лишних фильтров', () => {
		const view = fromSearch(
			'tab=handoffs&period=last_7&p=2&t=Часы&b=Apple&m=5&person=6&side=issue&page=2'
		);
		expect(handoffQuery(view, '2026-01-02')).toEqual({
			from: '2025-12-27',
			to: '2026-01-02',
			point_id: 2,
			device_type: 'Часы'
		});
		expect(handoffQuery({ ...plain, tab: 'handoffs', period: 'all' }, '2026-01-02')).toEqual({});
	});
});

it('склад различает все точки и остаток без точки, к заказам ноль не переходит', () => {
	const v = fromSearch('tab=stock&p=0&period=custom&from=2026-12-17&m=3&b=Acme');
	expect(v.tab).toBe('stock');
	expect(stockQuery(v, '2026-12-19')).toEqual({ point_id: 0, from: '2026-12-17' });
	expect(fromSearch(reportViewToSearch(v))).toEqual(v);
	expect(reportViewToSearch({ ...v, tab: 'orders' })).not.toContain('p=0');
	expect(fromSearch('tab=moves&p=0').servicePointId).toBeUndefined();
	expect(stockQuery(fromSearch('tab=stock&period=all'), '2026-12-19')).toEqual({});
	expect(stockQuery(fromSearch('tab=stock&p=3&period=today'), '2026-12-19')).toEqual({
		point_id: 3,
		from: '2026-12-19',
		to: '2026-12-19'
	});
});
