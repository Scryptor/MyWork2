// @vitest-environment node
import { settlement } from '#lib/orders/payments.test-helper.js';
import type { OrderListDetails } from '$api/OrderListDetails';
import type { OrderSummary } from '$api/OrderSummary';
import type { Status } from '$api/Status';
import { describe, expect, it } from 'vitest';
import { STATUSES, item } from '#lib/app/fixtures.test-helper.js';
import {
	appliedFilters,
	defaultView,
	deviceOf,
	displayedChips,
	estimateText,
	handoffOrdersHref,
	handoffPersonKey,
	handoffPersonLabels,
	hasFilters,
	isNoWarranty,
	isOverdueDiagnostics,
	issueWarranty,
	orderTotal,
	orderAmountText,
	orderColumnText,
	parseSavedViews,
	moreFilterMenu,
	quickFilterItems,
	resetFilters,
	remaining,
	needsReview,
	settlementBalance,
	viewFromSearch,
	viewToQuery,
	viewToSearch,
	withChips,
	withoutFilter,
	type OrdersView
} from './view.js';

describe('значения дополнительных колонок', () => {
	const details: OrderListDetails = {
		color: 'Синий',
		device_condition: 'Потёртости',
		completeness: 'Кабель',
		work_done: 'Замена экрана',
		internal_comment: 'Согласовано',
		warranty: '3 месяца',
		client_address: 'Садовая',
		client_source: 'Реклама',
		storage: 'Шкаф 5',
		pickup_point_id: 7,
		client_part: { name: 'Шлейф', pending: true },
		warranty_state: 'covered',
		updated_at: '2026-12-17T17:21:00',
		repair_days: null,
		status_days: 0,
		prepaid_on: '2026-11-30',
		last_payment_on: '2026-12-01',
		payment_method: 'transfer',
		extra_costs: 0,
		parts_cost: 120000,
		costs: 120000,
		profit: -15050,
		master_pay: 0
	};
	const pointName = (id: number) => (id === 7 ? 'Центр' : '');
	it('показывает нулевые расходы отдельно от запчастей и отрицательной прибыли', () => {
		const row = item(1, { details, final_price: 0, estimate_from: 0 });
		const text = (id: string) => orderColumnText(id, row, pointName);
		for (const id of [
			'extra_costs',
			'master_pay',
			'final_price',
			'discount',
			'urgency_fee',
			'estimate'
		]) {
			expect(text(id), id).toBe('0\u00a0₽');
		}
		expect(text('parts_cost')).toBe('1\u202f200\u00a0₽');
		expect(text('costs')).toBe('1\u202f200\u00a0₽');
		expect(text('profit')).toBe('−150,50\u00a0₽');
		expect(text('repair_days')).toBe('—');
		expect(text('status_days')).toBe('0');
	});

	it('отличает отсутствие сведений от нулевых сумм и наличного расчёта', () => {
		expect(orderColumnText('extra_costs', item(1), pointName)).toBe('0\u00a0₽');
		const old = item(1);
		Reflect.deleteProperty(old, 'details');
		const open = item(2, {
			details: { ...details, profit: null, master_pay: null, payment_method: null }
		});
		for (const id of ['profit', 'master_pay', 'final_price', 'estimate', 'partner_order_number']) {
			expect(orderColumnText(id, open, pointName), id).toBe('—');
		}
		for (const id of [
			'extra_costs',
			'parts_cost',
			'costs',
			'status_days',
			'payment_method',
			'updated_at',
			'pickup_point'
		]) {
			expect(orderColumnText(id, old, pointName), id).toBe('—');
		}
		expect(orderColumnText('payment_method', open, pointName)).toBe('Не указан');
	});

	it('показывает местные даты, способ оплаты и этап передачи детали', () => {
		const row = item(1, { details, partner_order_number: '000125' });
		const text = (id: string) => orderColumnText(id, row, pointName);
		expect(text('updated_at')).toBe('17 декабря 2026, 17:21');
		expect(text('prepaid_on')).toBe('30.11.2026');
		expect(text('last_payment_on')).toBe('01.12.2026');
		expect(text('payment_method')).toBe('Перевод');
		expect(text('partner_order_number')).toBe('000125');
		expect(text('storage')).toBe('Шкаф 5');
		expect(text('pickup_point')).toBe('Центр');
		expect(text('warranty_state')).toBe('Гарантия подтверждена');
		expect(text('client_part')).toBe('Клиент сам заказал · Шлейф');
		expect(
			orderColumnText(
				'client_part',
				item(2, { details: { ...details, client_part: { pending: false, name: '' } } }),
				pointName
			)
		).toBe('Клиент уже принёс');
	});
});

const summaryOf = (counts: Record<number, number>): OrderSummary => ({
	by_status: Object.entries(counts).map(([id, count]) => ({ status_id: Number(id), count })),
	need_call: 0,
	need_parts: 0,
	overdue_diagnostics: 0,
	stale_ready: 0
});

describe('viewToQuery', () => {
	it('«Текущие» запрашивают невыданные заказы точки, даже пока нет справочника статусов', () => {
		expect(viewToQuery(defaultView(), [], 7)).toMatchObject({
			issued: 'in_service',
			status_ids: undefined,
			service_point_id: 7,
			sort: 'received_at',
			descending: true
		});
	});

	it('ссылка «В работе» выбирает открытые заказы и диагностику, включая архивные статусы', () => {
		const view = viewFromSearch(new URLSearchParams('chips=work'));
		expect(viewToSearch(view)).toBe('chips=work');
		expect(hasFilters(view)).toBe(true);
		const statuses = [
			...STATUSES,
			{ ...STATUSES[0]!, id: 6, archived: true },
			{ ...STATUSES[2]!, id: 7, archived: true }
		];
		expect(viewToQuery(view, statuses, null)).toMatchObject({
			status_ids: [1, 2, 6],
			issued: undefined
		});
		const { main } = quickFilterItems(statuses, summaryOf({ 1: 4, 6: 2, 7: 3, 4: 10 }));
		expect(main[0]).toEqual({ id: 'current', label: 'Текущие', count: 9 });
		expect(main[1]).toEqual({ id: 'work', label: 'В работе', count: 6 });
		expect(main.some((i) => i.id === '6' || i.id === '7')).toBe(false);
		expect(resetFilters(view).chips).toEqual(['current']);
	});

	it('с добавлением «В работе» к текущим выданные остаются скрыты без справочника', () => {
		const view = withChips(defaultView(), ['work', 'current']);
		expect(viewToQuery(view, [], null)).toMatchObject({
			issued: 'in_service',
			status_ids: undefined
		});
	});

	it('множественный выбор добавляет к текущим только указанные выданные статусы', () => {
		const statuses = [
			...STATUSES,
			{ ...STATUSES[2]!, id: 5, archived: true },
			{ ...STATUSES[3]!, id: 6 }
		];
		const view = viewFromSearch(new URLSearchParams('chips=current,work,3,4'));
		expect(viewToSearch(view)).toBe('chips=current,work,3,4');
		expect(viewToQuery(view, statuses, null)).toMatchObject({
			issued: undefined,
			status_ids: [1, 2, 3, 5, 4]
		});
		for (const chips of [
			['issued', 'current'],
			['current', 'all']
		]) {
			expect(viewToQuery(withChips(view, chips), statuses, null)).toMatchObject({
				issued: undefined,
				status_ids: undefined
			});
		}
	});

	it('attention replaces chips', () => {
		expect(viewToQuery({ ...defaultView(), attention: 'call' }, STATUSES, null)).toMatchObject({
			need_call: true,
			issued: 'in_service',
			status_ids: undefined
		});
		expect(viewToQuery({ ...defaultView(), attention: 'parts' }, STATUSES, null)).toMatchObject({
			need_parts: true,
			issued: 'in_service',
			status_ids: undefined
		});
		expect(
			viewToQuery({ ...defaultView(), attention: 'longDiagnostics' }, STATUSES, null)
		).toMatchObject({ overdue_diagnostics: true, status_ids: undefined, issued: undefined });
		expect(viewToQuery({ ...defaultView(), attention: 'longReady' }, STATUSES, null)).toMatchObject(
			{ stale_ready: true, issued: undefined }
		);
	});

	it('issued alone asks for issued orders; all asks for any; status chips are their ids', () => {
		const v = defaultView();
		expect(viewToQuery({ ...v, chips: ['issued'] }, STATUSES, null)).toMatchObject({
			issued: 'issued',
			status_ids: undefined
		});
		expect(viewToQuery({ ...v, chips: ['all'] }, STATUSES, null)).toMatchObject({
			issued: undefined,
			status_ids: undefined
		});
		expect(viewToQuery({ ...v, chips: [] }, STATUSES, null).status_ids).toBeUndefined();
		expect(viewToQuery({ ...v, chips: ['3'] }, STATUSES, null).status_ids).toEqual([3]);
		// Ctrl+click adds: the union of what each chip asks for.
		expect(viewToQuery({ ...v, chips: ['work', '3'] }, STATUSES, null).status_ids).toEqual([
			1, 2, 3
		]);
		expect(viewToQuery({ ...v, chips: ['issued', '3'] }, STATUSES, null)).toMatchObject({
			issued: undefined,
			status_ids: [4, 3]
		});
		expect(viewToQuery({ ...v, chips: ['3', 'all'] }, STATUSES, null).status_ids).toBeUndefined();
	});

	it('statuses of «Фильтры» take the place of the chips', () => {
		const q = viewToQuery({ ...defaultView(), filters: { statusIds: [3, 4] } }, STATUSES, null);
		expect(q.status_ids).toEqual([3, 4]);
		expect(q.issued).toBeUndefined();
	});

	it('the point of the filters wins over the top bar', () => {
		expect(viewToQuery(defaultView(), STATUSES, 7).service_point_id).toBe(7);
		expect(viewToQuery({ ...defaultView(), filters: { pointId: 2 } }, STATUSES, 7)).toMatchObject({
			service_point_id: 2
		});
		expect(viewToQuery(defaultView(), STATUSES, null).service_point_id).toBeUndefined();
	});

	it('filters, periods, query, client and sort go to the server', () => {
		const v: OrdersView = {
			...defaultView(),
			query: '  a52 ',
			clientId: 12,
			sort: { columnId: 'device', descending: false },
			filters: {
				deviceType: 'Смартфон',
				brand: 'SAMSUNG',
				master: 'Антон',
				received: ['2026-11-01', '2026-11-15'],
				issued: [null, '2026-11-16'],
				needCall: true,
				needParts: false
			}
		};
		expect(viewToQuery(v, STATUSES, null)).toMatchObject({
			query: 'a52',
			client_id: 12,
			device_type: 'Смартфон',
			brand: 'SAMSUNG',
			master: 'Антон',
			received_from: '2026-11-01T00:00:00',
			received_to: '2026-11-15T23:59:59',
			issued_from: undefined,
			issued_to: '2026-11-16T23:59:59',
			need_call: true,
			need_parts: false,
			sort: 'device',
			descending: false
		});
		expect(viewToQuery(defaultView(), STATUSES, null)).toMatchObject({
			query: undefined,
			client_id: undefined
		});
	});

	it('the master filter goes by the user; an old text filter still goes by the name', () => {
		const byUser = viewToQuery({ ...defaultView(), filters: { masterId: 5 } }, STATUSES, null);
		expect(byUser.master_user_id).toBe(5);
		expect(byUser.master).toBeUndefined();
		const byName = viewToQuery({ ...defaultView(), filters: { master: 'Антон' } }, STATUSES, null);
		expect(byName.master).toBe('Антон');
		expect(byName.master_user_id).toBeUndefined();
	});
});

describe('the view in the address', () => {
	it('сохраняет новые фильтры вместе с периодом, статусом, колонками и сортировкой', () => {
		const search =
			'chips=issued&columns=id,extra_costs,parts_cost&sort=amount&desc=0&if=2026-11-15&zero_expenses=1&without_master=1&without_work=1';
		const v = viewFromSearch(new URLSearchParams(search));
		expect(v.filters).toEqual({
			issued: ['2026-11-15', null],
			zeroExpenses: true,
			withoutMaster: true,
			withoutWork: true
		});
		expect(viewToSearch(v)).toBe(search);
		expect(viewToQuery(v, STATUSES, null)).toMatchObject({
			issued: 'issued',
			issued_from: '2026-11-15T00:00:00',
			zero_expenses: true,
			without_master: true,
			without_work: true,
			sort: 'amount',
			descending: false
		});
		const cleared = resetFilters(v);
		expect(hasFilters(cleared)).toBe(false);
		expect(viewToSearch(cleared)).toBe('columns=id,extra_costs,parts_cost&sort=amount&desc=0');
	});

	it('«Без мастера» убирает противоречивый фильтр по имени или номеру из старой ссылки', () => {
		const v = viewFromSearch(new URLSearchParams('master=Антон&master_id=5&without_master=1'));
		expect(v.filters).toEqual({ withoutMaster: true });
		expect(viewToSearch(v)).toBe('without_master=1');
		expect(viewToQuery(v, STATUSES, null)).toMatchObject({
			without_master: true,
			master: undefined,
			master_user_id: undefined
		});
	});

	it.each(['client_source', 'client_address', 'profit', 'master_pay', 'storage'])(
		'не запрашивает недоступную сортировку %s из сохранённого вида',
		(id) => {
			const search = new URLSearchParams(`columns=id,${id}&sort=${id}&desc=0`);
			const restricted = viewFromSearch(search, []);
			expect(restricted.columns).toEqual(['id']);
			expect(viewToQuery(restricted, STATUSES, null)).toMatchObject({
				sort: 'received_at',
				descending: true
			});
			const full = viewFromSearch(search, ['orders_create', 'stock_view', 'reports_view']);
			expect(full.columns).toEqual(['id', id]);
			expect(viewToQuery(full, STATUSES, null)).toMatchObject({ sort: id, descending: false });
			expect(viewFromSearch(new URLSearchParams(`columns=${id}`), [])).toEqual(defaultView());
		}
	);

	it('без права на отчёты снимает только отбор из отчёта и отмечает это для списка', () => {
		const search = new URLSearchParams(
			'chips=all&q=Asus&receiver=3&issuer=open&zero_expenses=1&handoff_person=7&handoff_side=issue&handoff_point_id=5&handoff_from=2026-11-01&handoff_back=tab%3Dhandoffs'
		);
		const view = viewFromSearch(search, ['data_export']);
		expect(view.handoff).toBeUndefined();
		expect(view.handoffUnavailable).toBe(true);
		expect(viewToSearch(view)).toBe('chips=all&q=Asus&receiver=3&issuer=open&zero_expenses=1');
		expect(viewToQuery(view, STATUSES, 2)).toMatchObject({
			query: 'Asus',
			receiver: '3',
			issuer: 'open',
			zero_expenses: true,
			service_point_id: 2,
			handoff_person: undefined,
			handoff_side: undefined,
			handoff_point_id: undefined,
			handoff_from: undefined
		});
		const full = viewFromSearch(search, ['reports_view']);
		expect(full).toEqual(viewFromSearch(search));
		expect(full.handoff?.person).toBe('7');
		expect(full.handoffUnavailable).toBeUndefined();
	});

	it('visible payment columns round-trip without becoming a filter', () => {
		const v = viewFromSearch(new URLSearchParams('columns=id,paid,unknown,remaining,paid'));
		expect(v.columns).toEqual(['id', 'paid', 'remaining']);
		expect(viewToSearch(v)).toBe('columns=id,paid,remaining');
		expect(hasFilters(v)).toBe(false);
		expect(resetFilters({ ...v, query: 'вода' }).columns).toEqual(v.columns);
		expect(viewFromSearch(new URLSearchParams('columns=unknown'))).toEqual(defaultView());
	});

	it('round-trips through the address', () => {
		const v = {
			...defaultView(),
			query: 'a52',
			filters: { brand: 'Samsung', received: ['2026-11-01', null] as [string, null] }
		};
		expect(viewFromSearch(new URLSearchParams(viewToSearch(v)))).toEqual(v);
	});

	it('round-trips everything', () => {
		const v: OrdersView = {
			chips: ['3', 'issued'],
			attention: 'longReady',
			query: 'Иванов 921',
			clientId: 5,
			sort: { columnId: 'device', descending: false },
			filters: {
				deviceType: 'Ноутбук',
				brand: 'Asus',
				master: 'Антон',
				masterId: 5,
				pointId: 2,
				statusIds: [1, 3],
				received: [null, '2026-11-15'],
				issued: ['2026-10-01', '2026-10-31'],
				needCall: false,
				needParts: true
			}
		};
		expect(viewFromSearch(new URLSearchParams(viewToSearch(v)))).toEqual(v);
	});

	it('the default view is an empty address and an empty address is the default view', () => {
		expect(viewToSearch(defaultView())).toBe('');
		expect(viewFromSearch(new URLSearchParams(''))).toEqual(defaultView());
		expect(defaultView()).toEqual({
			chips: ['current'],
			attention: null,
			query: '',
			filters: {},
			sort: { columnId: 'received', descending: true },
			clientId: null
		});
	});

	it('the names of the address are short and fixed', () => {
		const v: OrdersView = {
			...defaultView(),
			chips: ['issued'],
			attention: 'call',
			query: 'a52',
			clientId: 5,
			sort: { columnId: 'id', descending: false },
			filters: { brand: 'Asus', statusIds: [1, 3], received: ['2026-11-01', null], needCall: true }
		};
		const p = new URLSearchParams(viewToSearch(v));
		expect(Object.fromEntries(p)).toEqual({
			chips: 'issued',
			attention: 'call',
			q: 'a52',
			client: '5',
			sort: 'id',
			desc: '0',
			brand: 'Asus',
			st: '1,3',
			rf: '2026-11-01',
			call: '1'
		});
	});

	it('garbage in the address gives the defaults', () => {
		const v = viewFromSearch(
			new URLSearchParams(
				'attention=later&sort=unknown&desc=x&client=abc&point=-1&st=x,&rf=15.11.2026&call=yes&chips=work,,7'
			)
		);
		expect(v).toEqual({ ...defaultView(), chips: ['work', '7'] });
	});

	it('an empty chips parameter selects nothing', () => {
		expect(viewFromSearch(new URLSearchParams('chips=')).chips).toEqual([]);
		expect(viewToSearch({ ...defaultView(), chips: [] })).toBe('chips=');
	});

	it('the attention keys of the sidebar are read', () => {
		for (const key of ['call', 'parts', 'longDiagnostics', 'longReady'] as const) {
			expect(viewFromSearch(new URLSearchParams(`attention=${key}`)).attention).toBe(key);
		}
	});
});

describe('changing the view', () => {
	it('a chip drops attention and the statuses of «Фильтры», keeps the rest', () => {
		const v: OrdersView = {
			...defaultView(),
			attention: 'call',
			query: 'a52',
			filters: { brand: 'Asus', statusIds: [3] }
		};
		expect(withChips(v, ['3'])).toEqual({
			...v,
			chips: ['3'],
			attention: null,
			filters: { brand: 'Asus' }
		});
	});

	it('the pressed chips: none while attention or statuses of «Фильтры» decide', () => {
		expect(displayedChips(defaultView())).toEqual(['current']);
		expect(displayedChips({ ...defaultView(), attention: 'parts' })).toEqual([]);
		expect(displayedChips({ ...defaultView(), filters: { statusIds: [3] } })).toEqual([]);
	});

	it('reset keeps only the sort', () => {
		const v: OrdersView = {
			chips: ['3'],
			attention: 'call',
			query: 'a52',
			clientId: 3,
			sort: { columnId: 'device', descending: false },
			filters: { brand: 'Asus' }
		};
		expect(resetFilters(v)).toEqual({ ...defaultView(), sort: v.sort });
		expect(hasFilters(v)).toBe(true);
		expect(hasFilters(resetFilters(v))).toBe(false);
		expect(hasFilters({ ...defaultView(), chips: ['all'] })).toBe(true);
		expect(hasFilters({ ...defaultView(), sort: v.sort })).toBe(false);
	});
});

describe('applied filters', () => {
	const ctx = {
		statusName: (id: number) => STATUSES.find((s) => s.id === id)?.name,
		pointName: (id: number) => (id === 1 ? 'Центр' : undefined),
		clientName: 'Тестова Анна',
		masterName: (id: number) => (id === 5 ? 'Борис' : undefined)
	};

	it('снимает каждый новый фильтр отдельно', () => {
		const v = {
			...defaultView(),
			filters: { zeroExpenses: true, withoutMaster: true, withoutWork: true }
		};
		const chips = appliedFilters(v, ctx);
		expect(chips).toEqual([
			{ id: 'zeroExpenses', label: 'Расходы сервиса 0\u00a0₽' },
			{ id: 'withoutMaster', label: 'Без мастера' },
			{ id: 'withoutWork', label: 'Без выполненных работ' }
		]);
		for (const { id } of chips) {
			expect(appliedFilters(withoutFilter(v, id), ctx)).toEqual(chips.filter((c) => c.id !== id));
		}
	});

	it('одинаковые имена различаются по ID, приёмщик и выдающий выбираются независимо', () => {
		const people = [
			{ user_id: 2, name: 'Ирина' },
			{ user_id: 7, name: 'Ирина' },
			{ user_id: null, name: '' },
			{ user_id: 9, name: 'Игорь' }
		];
		const labels = handoffPersonLabels(people);
		expect(people.map((p) => labels.get(handoffPersonKey(p)))).toEqual([
			'Ирина № 2',
			'Ирина № 7',
			'Без входа',
			'Игорь'
		]);
		const view = { ...defaultView(), filters: { receiver: '2', issuer: 'open' } };
		expect(viewFromSearch(new URLSearchParams(viewToSearch(view)))).toEqual(view);
		expect(viewToQuery(view, STATUSES, null)).toMatchObject({ receiver: '2', issuer: 'open' });
		expect(appliedFilters(view, { ...ctx, people: labels })).toEqual([
			{ id: 'receiver', label: 'Приёмщик: Ирина № 2' },
			{ id: 'issuer', label: 'Выдал: Без входа' }
		]);
		expect(withoutFilter(view, 'receiver').filters).toEqual({ issuer: 'open' });
		expect(withoutFilter(view, 'issuer').filters).toEqual({ receiver: '2' });
		expect(viewFromSearch(new URLSearchParams('receiver=-1&issuer=0')).filters).toEqual({});
	});

	it('берёт условия из отчёта, отдельно сбрасывает их и сохраняет адрес расшифровки', () => {
		const back = '/reports?tab=handoffs&period=all&person=7&page=2';
		const href = handoffOrdersHref(
			{
				person: '7',
				side: 'issue',
				device_type: 'Часы + наушники',
				from: '2026-11-01',
				to: '2026-11-30'
			},
			back
		);
		expect(href).toMatch(/^orders\?/);
		const url = new URL(href, 'http://localhost');
		expect(url.pathname).toBe('/orders');
		const view = viewFromSearch(url.searchParams);
		expect(view.chips).toEqual(['all']);
		expect(view.handoff?.reportSearch).toBe(back.split('?')[1]);
		const query = viewToQuery(view, STATUSES, 1);
		expect(query.service_point_id).toBeUndefined();
		expect(query.status_ids).toBeUndefined();
		expect(query.issued).toBeUndefined();
		expect(query.issued_from).toBeUndefined();
		expect(query.received_to).toBeUndefined();
		expect(query).toMatchObject({
			handoff_person: '7',
			handoff_side: 'issue',
			handoff_device_type: 'Часы + наушники',
			handoff_from: '2026-11-01',
			handoff_to: '2026-11-30'
		});
		expect(appliedFilters(view, ctx)).toEqual([
			{
				id: 'handoff',
				label: 'Выдача: № 7 · 01.11.2026 – 30.11.2026 · Все точки · Часы + наушники'
			}
		]);
		const cleared = withoutFilter({ ...view, query: 'часы' }, 'handoff');
		expect(cleared).toEqual({ ...defaultView(), chips: ['all'], query: 'часы' });
		expect(viewToQuery(cleared, STATUSES, 1).service_point_id).toBe(1);
	});

	it('точка операции передаётся отдельно от текущей точки, «Все» не задаёт вид действия', () => {
		const href = handoffOrdersHref({ person: 'open', point_id: 3 }, '/reports?tab=handoffs');
		const view = viewFromSearch(new URL(href, 'http://localhost').searchParams);
		const query = viewToQuery(view, STATUSES, 1);
		expect(query).toMatchObject({ handoff_person: 'open', handoff_point_id: 3 });
		expect(query.handoff_side).toBeUndefined();
		expect(query.service_point_id).toBeUndefined();
	});

	it('each chosen filter is a chip; removing one leaves the others', () => {
		const v: OrdersView = {
			...defaultView(),
			clientId: 3,
			filters: {
				deviceType: 'Ноутбук',
				brand: 'SAMSUNG',
				master: 'Антон',
				pointId: 1,
				statusIds: [2, 3],
				received: ['2026-11-01', '2026-11-15'],
				issued: [null, '2026-11-16'],
				needCall: true,
				needParts: false
			}
		};
		const chips = appliedFilters(v, ctx);
		expect(chips.map((c) => c.label)).toEqual([
			'Клиент: Тестова Анна',
			'Тип: Ноутбук',
			'Бренд: SAMSUNG',
			'Мастер: Антон',
			'Точка: Центр',
			'Статусы: Диагностика, Готов',
			'Принят: 01.11.2026 – 15.11.2026',
			'Выдан: по 16.11.2026',
			'Позвонить',
			'Заказать запчасть: нет'
		]);
		let rest = v;
		for (const c of chips) rest = withoutFilter(rest, c.id);
		expect(rest).toEqual(defaultView());
		const noBrand = withoutFilter(v, chips.find((c) => c.label.startsWith('Бренд'))!.id);
		expect(noBrand.filters.brand).toBeUndefined();
		expect(noBrand.filters.master).toBe('Антон');
	});

	it('the master of the filter is named; an unknown one by number; an old view by its text', () => {
		const chip = (filters: OrdersView['filters']) =>
			appliedFilters({ ...defaultView(), filters }, ctx).map((c) => c.label);
		expect(chip({ masterId: 5 })).toEqual(['Мастер: Борис']);
		expect(chip({ masterId: 9 })).toEqual(['Мастер: № 9']);
		expect(chip({ master: 'Антон' })).toEqual(['Мастер: Антон']);
		const v: OrdersView = { ...defaultView(), filters: { masterId: 5 } };
		expect(withoutFilter(v, 'masterId')).toEqual(defaultView());
	});

	it('one status, a period from a day, a client still loading', () => {
		const v: OrdersView = {
			...defaultView(),
			clientId: 3,
			filters: { statusIds: [3], received: ['2026-11-01', null] }
		};
		expect(appliedFilters(v, { ...ctx, clientName: null }).map((c) => c.label)).toEqual([
			'Клиент: …',
			'Статус: Готов',
			'Принят: с 01.11.2026'
		]);
	});
});

describe('quick filters', () => {
	const WITH_AGREED: Status[] = [
		...STATUSES.slice(0, 2),
		{
			id: 5,
			name: 'Согласовано',
			kind: 'open',
			color: 'indigo',
			warranty_intake: false,
			sort_order: 2,
			archived: false
		},
		{
			id: 6,
			name: 'Старый',
			kind: 'open',
			color: 'gray',
			warranty_intake: false,
			sort_order: 3,
			archived: true
		},
		...STATUSES.slice(2)
	];

	it('«Текущие», «В работе», статусы со счётчиками, «Выданные», «Все»', () => {
		const { main, more } = quickFilterItems(WITH_AGREED, summaryOf({ 1: 4, 2: 3, 5: 1, 3: 10 }));
		expect(main).toEqual([
			{ id: 'current', label: 'Текущие', count: 18 },
			{ id: 'work', label: 'В работе', count: 8 },
			{ id: '1', label: 'Принят', count: 4, color: 'gray' },
			{ id: '2', label: 'Диагностика', count: 3, color: 'blue' },
			{ id: '5', label: 'Согласовано', count: 1, color: 'indigo' },
			{ id: '3', label: 'Готов', count: 10, color: 'green' },
			{ id: 'issued', label: 'Выданные', count: 0 },
			{ id: 'all', label: 'Все' }
		]);
		// Issued statuses are «Выданные»; each of them can still be picked.
		expect(more).toEqual([{ id: '4', label: 'Выдан', count: 0, color: 'slate', issued: true }]);
	});

	it('«Выданные» counts the orders of every issued status, archived ones too', () => {
		const two: Status[] = [
			...WITH_AGREED,
			{
				id: 7,
				name: 'Выдан по гарантии',
				kind: 'issued',
				color: 'slate',
				warranty_intake: false,
				sort_order: 9,
				archived: false
			},
			{
				id: 8,
				name: 'Выдан давно',
				kind: 'issued',
				color: 'slate',
				warranty_intake: false,
				sort_order: 10,
				archived: true
			}
		];
		const { main } = quickFilterItems(two, summaryOf({ 4: 50, 7: 5, 8: 2 }));
		expect(main.find((i) => i.id === 'issued')).toEqual({
			id: 'issued',
			label: 'Выданные',
			count: 57
		});
	});

	it('the menu puts issued statuses under «Выданные по статусам»', () => {
		const { more } = quickFilterItems(WITH_AGREED, summaryOf({ 1: 4, 2: 3, 3: 10, 4: 50 }));
		expect(moreFilterMenu(more, [])).toEqual([
			{ item: more[0] },
			{ heading: 'Выданные по статусам' },
			{ item: more[1] }
		]);
	});

	it('the menu has no heading without issued statuses', () => {
		const { more } = quickFilterItems(
			WITH_AGREED.filter((s) => s.kind !== 'issued'),
			summaryOf({ 1: 4, 2: 3, 3: 10 })
		);
		expect(moreFilterMenu(more, [])).toEqual([
			{ item: { id: '5', label: 'Согласовано', count: 0, color: 'indigo' } }
		]);
	});

	it('one issued status and nothing else: no menu', () => {
		const { more } = quickFilterItems(WITH_AGREED, summaryOf({ 1: 4, 2: 3, 5: 1, 3: 10 }));
		expect(more.map((i) => i.id)).toEqual(['4']);
		expect(moreFilterMenu(more, [])).toEqual([]);
		// Two issued statuses are worth a menu.
		const two: Status[] = [
			...WITH_AGREED,
			{
				id: 7,
				name: 'Выдан по гарантии',
				kind: 'issued',
				color: 'slate',
				warranty_intake: false,
				sort_order: 9,
				archived: false
			}
		];
		const both = quickFilterItems(two, summaryOf({ 1: 4, 2: 3, 5: 1, 3: 10 })).more;
		expect(moreFilterMenu(both, [])).toMatchObject([
			{ heading: 'Выданные по статусам' },
			{ item: { id: '4', label: 'Выдан' } },
			{ item: { id: '7', label: 'Выдан по гарантии' } }
		]);
		// A picked one is on the chips, so one is left.
		expect(moreFilterMenu(both, ['4'])).toEqual([]);
	});

	it('statuses without orders go to more', () => {
		const { main, more } = quickFilterItems(WITH_AGREED, summaryOf({ 1: 4, 2: 3, 3: 10, 4: 50 }));
		expect(main.map((i) => i.id)).toEqual(['current', 'work', '1', '2', '3', 'issued', 'all']);
		expect(more).toEqual([
			{ id: '5', label: 'Согласовано', count: 0, color: 'indigo' },
			{ id: '4', label: 'Выдан', count: 50, color: 'slate', issued: true }
		]);
	});

	it('before the summary comes: every status in work, no counts', () => {
		const { main, more } = quickFilterItems(WITH_AGREED, null);
		expect(main.map((i) => [i.id, i.count])).toEqual([
			['current', undefined],
			['work', undefined],
			['1', undefined],
			['2', undefined],
			['5', undefined],
			['3', undefined],
			['issued', undefined],
			['all', undefined]
		]);
		expect(more.map((i) => i.id)).toEqual(['4']);
	});
});

describe('cells', () => {
	it('device is brand and model, or the type when both are empty', () => {
		expect(deviceOf(item(1, { brand: 'Samsung', model: 'Galaxy A52' }))).toBe('Samsung Galaxy A52');
		expect(deviceOf(item(1, { brand: '', model: '', device_type: 'Телефон' }))).toBe('Телефон');
	});

	it('estimate is a range, one sum, or empty', () => {
		expect(estimateText(item(1, { estimate_from: 600000, estimate_to: 700000 }))).toBe(
			'6\u202f000–7\u202f000'
		);
		expect(estimateText(item(1, { estimate_from: 600000, estimate_to: 600000 }))).toBe(
			'6\u202f000'
		);
		expect(estimateText(item(1, { estimate_from: 600000 }))).toBe('6\u202f000');
		expect(estimateText(item(1))).toBe('');
	});

	it('«0 мес» and «0 дней» are both «без гарантии»: the term decides, not its unit', () => {
		expect(isNoWarranty({ warranty_term: { unit: 'months', value: 0 } })).toBe(true);
		expect(isNoWarranty({ warranty_term: { unit: 'days', value: 0 } })).toBe(true);
		expect(isNoWarranty({ warranty_term: { unit: 'days', value: 30 } })).toBe(false);
		expect(isNoWarranty({ warranty_term: null })).toBe(false);
	});

	it('«Выдать» starts with the order’s warranty, the default only when there is none', () => {
		expect(issueWarranty({ warranty: '3 месяца', warranty_term: null }, '30 дней')).toBe(
			'3 месяца'
		);
		expect(issueWarranty({ warranty: ' ', warranty_term: null }, '30 дней')).toBe('30 дней');
		expect(
			issueWarranty({ warranty: '0 мес', warranty_term: { unit: 'months', value: 0 } }, '30 дней')
		).toBe('0 мес');
	});

	it('long diagnostics: a diagnostics order received more than the days ago', () => {
		const now = { year: 2026, month: 11, day: 16, hour: 12, minute: 0, second: 0 };
		const o = (received_at: string) => item(1, { received_at });
		expect(isOverdueDiagnostics(o('2026-11-11T11:59:59'), 'diagnostics', now, 5)).toBe(true);
		expect(isOverdueDiagnostics(o('2026-11-11T12:00:00'), 'diagnostics', now, 5)).toBe(false);
		expect(isOverdueDiagnostics(o('2026-11-01T10:00:00'), 'open', now, 5)).toBe(false);
		expect(isOverdueDiagnostics(o('не дата'), 'diagnostics', now, 5)).toBe(false);
	});
});

describe('saved views', () => {
	it('reads names and addresses, drops anything else', () => {
		expect(parseSavedViews(null)).toEqual([]);
		expect(parseSavedViews('{')).toEqual([]);
		expect(parseSavedViews('{"name":"x"}')).toEqual([]);
		expect(
			parseSavedViews(
				JSON.stringify([
					{ name: 'Готовые Samsung', search: 'chips=3&brand=Samsung' },
					{ name: '', search: 'chips=3' },
					{ name: 'Без адреса' },
					'строка',
					{ name: 'Прежний', search: '' }
				])
			)
		).toEqual([
			{ name: 'Готовые Samsung', search: 'chips=3&brand=Samsung' },
			{ name: 'Прежний', search: 'chips=work' }
		]);
	});
});

it('считает итог по текущим правилам, округляя скидку и срочность по отдельности', () => {
	const draft = {
		final_price: 100_004,
		discount_rule: { percent_bps: 1250 },
		urgency_rule: { percent_bps: 2000 }
	};
	expect(orderTotal(draft)).toBe(107_504);
	expect(remaining(draft, 50_000)).toBe(57_504);
	expect(orderTotal({ ...draft, final_price: null })).toBeNull();
	expect(orderTotal({ ...draft, final_price: 0 })).toBe(0);
});

// Те же примеры в crates/mw-domain/src/settlement.rs. Суммы в рублях.
it.each([
	['open', null, 0, null, false],
	['historical', 5000, 0, null, false],
	['settled', 3500, 1000, 2500, true],
	['settled', 3500, 3500, 0, false],
	['collectible', 3500, 1000, 2500, false],
	['collectible', null, 0, null, true],
	['previous', null, 0, null, true],
	['waived', null, 0, null, true],
	['buyout', null, 0, null, true],
	['review', 3500, 3500, 0, true],
	['open', 1000, 1500, -500, false]
] as const)(
	'остаток и сверка для %s при цене %s и оплате %i',
	(kind, price, paid, expected, review) => {
		const decision = settlement(kind);
		const balance = settlementBalance(price === null ? null : price * 100, paid * 100, decision);
		expect(balance).toBe(expected === null ? null : expected * 100);
		expect(needsReview(decision, balance)).toBe(review);
	}
);

it('заказ без решения и цены не требует сверки', () => {
	expect(needsReview(null, null)).toBe(false);
	expect(needsReview(undefined, null)).toBe(false);
});

it('remaining uses all payments and the discount and keeps an overpayment', () => {
	expect(remaining({ final_price: 3500, discount: 500 }, 1000)).toBe(2000);
	expect(remaining({ final_price: null, discount: 500 }, 1000)).toBeNull();
	expect(remaining({ final_price: 1000, discount: 100 }, 1100)).toBe(-200);
});

it('в колонке суммы у старой выдачи без цены сохраняется оценка при неизвестном расчёте', () => {
	const row = item(7, {
		settlement: settlement('historical'),
		final_price: null,
		estimate_from: 100_000,
		estimate_to: 120_000
	});
	expect(orderAmountText(row)).toBe('≈ 1\u202f000–1\u202f200');
	expect(orderAmountText({ ...row, estimate_from: null, estimate_to: null })).toBe('—');
	expect(orderAmountText({ ...row, final_price: 0 })).toMatch(/^0\s*₽$/);
});

it('остаток старой выдачи неизвестен до сверки и не включает ранее принятые деньги', () => {
	const o = item(7, { final_price: 500_000, settlement: settlement('historical') });
	expect(remaining(o, 0)).toBeNull();
	o.settlement = settlement('verified_history', { verified_debt: 45_000, verified_paid: 30_000 });
	expect(remaining(o, 40_000)).toBe(35_000);
	expect(remaining(o, 85_000)).toBe(-10_000);
	expect(orderTotal(o)).toBe(500_000);
});

it('уступка уменьшает выручку, при пересмотре цены продолжает действовать', () => {
	const o = item(8, {
		final_price: 350_000,
		discount: 20_000,
		urgency_fee: 10_000,
		settlement: settlement('review', { waiver: 200_000 })
	});
	expect(orderTotal(o)).toBe(140_000);
	expect(remaining(o, 50_000)).toBe(90_000);
});

it('ограничивает старую скидку ценой со срочностью в списке и карточке', () => {
	expect(remaining({ final_price: 300, discount: 500 }, 0)).toBe(0);
	const draft = {
		final_price: 300,
		discount_rule: { amount: 500 },
		urgency_rule: { amount: 100 }
	};
	expect(remaining(draft, 0)).toBe(0);
	expect(remaining({ ...draft, urgency_rule: { amount: 500 } }, 300)).toBe(0);
	expect(remaining(draft, 100)).toBe(-100);
});
