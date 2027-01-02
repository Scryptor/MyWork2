import { settlement } from './payments.test-helper.js';
import type { OrderListQuery } from '$api/OrderListQuery';
import type { OrderPage } from '$api/OrderPage';
import { describe, expect, it, vi } from 'vitest';
import { watchListChanges } from '#lib/api/order-events.js';
import { setToken, clearToken } from '#lib/api/session.js';
import { ApiError } from '#lib/api/client.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { item, order } from '#lib/app/fixtures.test-helper.js';
import {
	PAGE_SIZE,
	createOrderList,
	withOrder,
	withPaid,
	watchLocalListChanges
} from './list.svelte.js';
import { emitOrderChanged, emitOrderPaid, emitOrderPartsChanged } from './events.js';

interface Call {
	q: OrderListQuery;
	signal: AbortSignal | undefined;
	answer: (p: OrderPage) => void;
	fail: (e: unknown) => void;
}

/** A listOrders whose answers the test gives by hand, in any order. */
function fakeServer() {
	const calls: Call[] = [];
	const fetchPage = vi.fn(
		(q: OrderListQuery, signal?: AbortSignal) =>
			new Promise<OrderPage>((answer, fail) => {
				calls.push({ q, signal, answer, fail });
				signal?.addEventListener('abort', () =>
					fail(new DOMException('The operation was aborted.', 'AbortError'))
				);
			})
	);
	return { calls, fetchPage };
}

const ids = (from: number, n: number) => Array.from({ length: n }, (_, i) => item(from + i));
const flush = () => new Promise((r) => setTimeout(r, 0));

describe('createOrderList', () => {
	it('объединяет пять сетевых обновлений тысячи заказов в одно чтение двух страниц', async () => {
		vi.useFakeTimers();
		const sockets: EventTarget[] = [];
		vi.stubGlobal(
			'WebSocket',
			class extends EventTarget {
				constructor() {
					super();
					sockets.push(this);
				}
				close() {}
			}
		);
		vi.stubGlobal('fetch', async () => new Response(JSON.stringify('ticket')));
		setToken('test-token', false, 1);
		const rows = ids(1, 1000);
		const fetchPage = vi.fn(async ({ limit = PAGE_SIZE, offset = 0 }: OrderListQuery) => {
			if (limit === 500) await new Promise((resolve) => setTimeout(resolve, 100));
			return { items: rows.slice(offset, offset + limit), total: rows.length };
		});
		const list = createOrderList(fetchPage);
		const stop = watchListChanges('orders', () => list.refresh(), 300);
		try {
			list.load({});
			await vi.advanceTimersByTimeAsync(0);
			for (let i = PAGE_SIZE; i < 1000; i += PAGE_SIZE) {
				list.loadMore();
				await vi.advanceTimersByTimeAsync(0);
			}
			expect(list.rows).toHaveLength(1000);
			fetchPage.mockClear();
			for (let i = 0; i < 5; i++) {
				sockets[0]!.dispatchEvent(new MessageEvent('message', { data: 'updated' }));
				await vi.advanceTimersByTimeAsync(20);
			}
			await vi.advanceTimersByTimeAsync(900);
			expect(fetchPage).toHaveBeenCalledTimes(2);
			expect(fetchPage.mock.calls.map(([q]) => q.offset)).toEqual([0, 500]);
			sockets[0]!.dispatchEvent(new MessageEvent('message', { data: 'updated' }));
			stop();
			await vi.advanceTimersByTimeAsync(400);
			expect(fetchPage).toHaveBeenCalledTimes(2);
		} finally {
			stop();
			list.dispose();
			clearToken();
			vi.unstubAllGlobals();
			vi.useRealTimers();
		}
	});

	it('после оплаты заказа со следующей страницы обновляет сортировку, но пропускает чтение', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({ sort: 'paid', descending: true });
		calls[0]!.answer({ items: ids(1, PAGE_SIZE), total: PAGE_SIZE + 1 });
		await flush();
		const stop = watchLocalListChanges(list, true);
		vi.useFakeTimers();
		try {
			emitOrderPaid(101, { paid: 0, prepayment: 0 });
			await vi.runAllTimersAsync();
			expect(calls).toHaveLength(1);
			emitOrderPaid(101, { paid: 150_000, prepayment: 150_000, written: true });
			await vi.runAllTimersAsync();
			expect(calls[1]?.q).toEqual({ sort: 'paid', descending: true, offset: 0, limit: PAGE_SIZE });
			calls[1]!.answer({
				items: [item(101, { paid: 150_000, prepayment: 150_000 }), ...ids(1, PAGE_SIZE - 1)],
				total: PAGE_SIZE + 1
			});
			await vi.runAllTimersAsync();
			expect(list.rows[0]?.id).toBe(101);
		} finally {
			stop();
			vi.useRealTimers();
			list.dispose();
		}
	});

	it.each([true, false])(
		'с фильтром по приёмщику обновляет группу заказов одним запросом, режим без входа %s',
		async (openMode) => {
			const { calls, fetchPage } = fakeServer();
			const list = createOrderList(fetchPage);
			list.load({ receiver: 'open' });
			calls[0]!.answer({ items: ids(1, 2), total: 2 });
			await flush();
			const stop = watchLocalListChanges(list, openMode, true);
			vi.useFakeTimers();
			try {
				emitOrderChanged(order(1));
				emitOrderChanged(order(2));
				expect(calls).toHaveLength(1);
				await vi.runAllTimersAsync();
				expect(calls).toHaveLength(2);
				expect(calls[1]?.q.receiver).toBe('open');
			} finally {
				stop();
				vi.useRealTimers();
				list.dispose();
			}
		}
	);

	it('перечитывает срок ремонта и дни в статусе при смене дня мастерской', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({ sort: 'status_days', descending: true });
		calls[0]!.answer({ items: [item(7)], total: 1 });
		await flush();
		vi.useFakeTimers();
		let stop: (() => void) | undefined;
		try {
			vi.setSystemTime(new Date('2026-01-02T03:04:05Z'));
			serverClock.sync('2026-12-17T23:59:58', 'Europe/Moscow');
			stop = list.watchDay('Europe/Moscow');
			document.dispatchEvent(new Event('visibilitychange'));
			await vi.advanceTimersByTimeAsync(1999);
			expect(calls).toHaveLength(1);
			await vi.advanceTimersByTimeAsync(1);
			expect(calls[1]?.q).toEqual({
				sort: 'status_days',
				descending: true,
				offset: 0,
				limit: PAGE_SIZE
			});
			const fresh = item(7);
			fresh.details.status_days = 1;
			fresh.details.repair_days = 3;
			calls[1]!.answer({ items: [fresh], total: 1 });
			await vi.advanceTimersByTimeAsync(0);
			expect(list.rows[0]?.details).toMatchObject({ status_days: 1, repair_days: 3 });
			document.dispatchEvent(new Event('visibilitychange'));
			expect(calls).toHaveLength(2);
			stop();
			await vi.advanceTimersByTimeAsync(86_400_000);
			expect(calls).toHaveLength(2);
		} finally {
			stop?.();
			vi.useRealTimers();
			list.dispose();
		}
	});

	it('без подписки перечитывает расчёты после записи, объединяя изменения и пропуская простое чтение', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({ zero_expenses: true });
		calls[0]!.answer({ items: [item(7)], total: 1 });
		await flush();
		const stop = watchLocalListChanges(list, true);
		vi.useFakeTimers();
		try {
			emitOrderPaid(7, { paid: 0, prepayment: 0 });
			await vi.runAllTimersAsync();
			expect(calls).toHaveLength(1);
			emitOrderPaid(7, { paid: 150_000, prepayment: 150_000 });
			expect(list.rows[0]?.paid).toBe(150_000);
			await vi.runAllTimersAsync();
			expect(calls[1]?.q).toEqual({ zero_expenses: true, offset: 0, limit: 100 });
			const row = item(7, { paid: 150_000, prepayment: 150_000 });
			row.details.last_payment_on = '2026-12-17';
			calls[1]!.answer({ items: [row], total: 1 });
			await vi.runAllTimersAsync();
			expect(list.rows[0]?.details.last_payment_on).toBe('2026-12-17');
			emitOrderPartsChanged();
			emitOrderPartsChanged();
			await vi.runAllTimersAsync();
			expect(calls).toHaveLength(3);
			calls[2]!.answer({ items: [row], total: 1 });
			await vi.runAllTimersAsync();
			emitOrderChanged(order(7, { extra_costs: 100 }));
			await vi.runAllTimersAsync();
			calls[3]!.answer({ items: [], total: 0 });
			await vi.runAllTimersAsync();
			expect(list.rows).toEqual([]);
			emitOrderPartsChanged();
			stop();
			await vi.runAllTimersAsync();
			expect(calls).toHaveLength(4);
		} finally {
			stop();
			vi.useRealTimers();
			list.dispose();
		}
	});

	it('a new load aborts the previous one and loadMore makes a new array', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({ query: 'старый' });
		list.load({ query: 'новый' });
		expect(list.loading).toBe(true);
		expect(calls[0]!.signal?.aborted).toBe(true);
		expect(calls[1]!.q).toEqual({ query: 'новый', limit: PAGE_SIZE, offset: 0 });
		calls[1]!.answer({ items: ids(1, PAGE_SIZE), total: 150 });
		await flush();
		expect(list.loading).toBe(false);
		expect(list.rows).toHaveLength(PAGE_SIZE);
		expect(list.total).toBe(150);

		const first = list.rows;
		list.loadMore();
		list.loadMore(); // one request at a time
		expect(calls).toHaveLength(3);
		expect(calls[2]!.q).toEqual({ query: 'новый', limit: PAGE_SIZE, offset: PAGE_SIZE });
		calls[2]!.answer({ items: ids(PAGE_SIZE + 1, 50), total: 150 });
		await flush();
		expect(list.rows).not.toBe(first);
		expect(list.rows).toHaveLength(150);
		expect(first).toHaveLength(PAGE_SIZE);

		// Everything is here: nothing more to ask.
		list.loadMore();
		expect(calls).toHaveLength(3);
	});

	it('the page size is 100', () => {
		expect(PAGE_SIZE).toBe(100);
	});

	it('an answer to an aborted load changes nothing', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({ query: 'а' });
		list.load({ query: 'б' });
		calls[1]!.answer({ items: ids(10, 2), total: 2 });
		calls[0]!.answer({ items: ids(1, 5), total: 5 });
		await flush();
		expect(list.rows.map((r) => r.id)).toEqual([10, 11]);
		expect(list.total).toBe(2);
	});

	it('a new load drops a page more that is on its way', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({});
		calls[0]!.answer({ items: ids(1, PAGE_SIZE), total: 300 });
		await flush();
		list.loadMore();
		list.load({ query: 'другое' });
		expect(calls[1]!.signal?.aborted).toBe(true);
		calls[2]!.answer({ items: ids(500, 1), total: 1 });
		await flush();
		expect(list.rows.map((r) => r.id)).toEqual([500]);
	});

	it('orders that moved between pages are not shown twice', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({});
		calls[0]!.answer({ items: ids(1, PAGE_SIZE), total: 102 });
		await flush();
		list.loadMore();
		calls[1]!.answer({ items: [item(PAGE_SIZE), item(PAGE_SIZE + 1)], total: 102 });
		await flush();
		expect(list.rows.map((r) => r.id).slice(-2)).toEqual([PAGE_SIZE, PAGE_SIZE + 1]);
		expect(new Set(list.rows.map((r) => r.id)).size).toBe(list.rows.length);
	});

	it('a failed load drops the rows of the last view and keeps its error until the next one', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({});
		calls[0]!.answer({ items: ids(1, 3), total: 3 });
		await flush();
		list.load({ query: 'другое' });
		const e = new ApiError(0, 'network', 'Нет связи с сервером', null);
		calls[1]!.fail(e);
		await flush();
		expect(list.error).toBe(e);
		expect(list.loading).toBe(false);
		expect(list.rows).toEqual([]);
		expect(list.total).toBe(0);
		list.load({});
		expect(list.error).toBeNull();
		calls[2]!.fail(new TypeError('boom'));
		await flush();
		expect(list.error).toBeInstanceOf(ApiError);
	});

	it('a failed page more keeps the rows and may be asked again', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({});
		calls[0]!.answer({ items: ids(1, PAGE_SIZE), total: 150 });
		await flush();
		list.loadMore();
		calls[1]!.fail(new ApiError(0, 'network', 'Нет связи с сервером', null));
		await flush();
		expect(list.rows).toHaveLength(PAGE_SIZE);
		expect(list.error).not.toBeNull();
		list.loadMore();
		expect(calls[2]!.q.offset).toBe(PAGE_SIZE);
		expect(list.error).toBeNull();
	});

	it('после исправления и очистки номера партнёра строка обновляется без повторного запроса', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({ query: 'Орбита' });
		calls[0]!.answer({ items: [item(7, { partner_order_number: '1220' })], total: 1 });
		await flush();
		list.replace(order(7, { partner_order_number: '1221', version: 2 }));
		expect(list.rows[0]?.partner_order_number).toBe('1221');
		list.replace(order(7, { partner_order_number: null, version: 3 }));
		list.replace(order(7, { partner_order_number: '1220', version: 1 }));
		expect(list.rows[0]?.partner_order_number).toBeNull();
		expect(calls).toHaveLength(1);
	});

	it('replace updates the order fields of a row and leaves the client fields', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({});
		const row = item(7, {
			client_name: 'ТЕСТОВ ИВАН',
			client_phone: '+79001112233',
			client_blacklisted: true,
			status_id: 1
		});
		calls[0]!.answer({ items: [item(6), row, item(8)], total: 3 });
		await flush();
		const before = list.rows;
		list.replace(
			order(7, {
				client_id: 999,
				status_id: 3,
				master: 'Антон',
				final_price: 650000,
				need_call: true,
				version: 2
			})
		);
		expect(list.rows).not.toBe(before);
		expect(list.rows[1]).toEqual({
			...row,
			status_id: 3,
			master: 'Антон',
			final_price: 650000,
			need_call: true,
			version: 2
		});
		expect(list.rows[0]).toBe(before[0]);

		// A row that no longer fits the view stays until the next load; an older answer is ignored.
		list.replace(order(7, { status_id: 1, version: 1 }));
		expect(list.rows[1]!.status_id).toBe(3);
		// An order that is not in the list is not added.
		const now = list.rows;
		list.replace(order(42, { version: 5 }));
		expect(list.rows).toBe(now);
	});
});

describe('withOrder', () => {
	it('обновляет сведения об устройстве и мастере одновременно с ценой, сохраняя поля списка', () => {
		const row = item(7);
		row.details = {
			...row.details,
			work_done: 'Осмотр',
			client_address: 'Садовая',
			client_source: 'Сайт',
			storage: 'А-4',
			parts_cost: 1900,
			costs: 2400,
			profit: 500,
			master_pay: 200
		};
		const saved = order(7, {
			serial_kind: 'sn',
			color: 'Белый',
			completeness: 'Кабель',
			device_condition: 'Скол',
			work_done: 'Замена экрана',
			warranty: '30 дней',
			internal_comment: 'Проверить',
			master: 'Мастер',
			master_user_id: 8,
			device_password: 'образец',
			device_pattern: '1258',
			final_price: 13000,
			service_point_id: 4,
			extra_costs: 1200,
			updated_at: '2026-11-18T12:00:00',
			client_part_info: { name: 'Экран', pending: true },
			device: {
				device_id: 'sample',
				device_version: 1,
				related_order_id: 2,
				warranty_state: 'pending',
				conclusion: ''
			},
			version: 3
		});
		const updated = withOrder(row, saved);
		expect(row.details.work_done).toBe('Осмотр');
		expect(updated).toEqual({
			...row,
			serial_kind: 'sn',
			master: 'Мастер',
			master_user_id: 8,
			final_price: 13000,
			service_point_id: 4,
			version: 3,
			details: {
				...row.details,
				color: 'Белый',
				completeness: 'Кабель',
				device_condition: 'Скол',
				work_done: 'Замена экрана',
				warranty: '30 дней',
				internal_comment: 'Проверить',
				extra_costs: 1200,
				updated_at: '2026-11-18T12:00:00',
				pickup_point_id: 4,
				client_part: { name: 'Экран', pending: true },
				warranty_state: 'pending'
			}
		});
	});

	it('не создаёт неполные колонки для строки прежнего сервера', () => {
		const row = item(7);
		Reflect.deleteProperty(row, 'details');
		const updated = withOrder(row, order(7, { work_done: 'Замена', master_user_id: 8 }));
		expect(updated.details).toBeUndefined();
		expect(updated.master_user_id).toBe(8);
	});

	it('обновляет подписи после выдачи и приёма по гарантии', () => {
		const received_by = { user_id: 1, name: 'Анна', at: '2026-11-15T10:24:00' };
		const issued_by = { user_id: 2, name: 'Игорь', at: '2026-11-20T12:00:00' };
		const issued = withOrder(item(7), order(7, { received_by, issued_by }));
		expect(issued).toMatchObject({ received_by, issued_by });
		const accepted = { user_id: 3, name: 'Павел', at: '2026-11-21T11:00:00' };
		const warranty = withOrder(issued, order(7, { received_by: accepted, issued_by: null }));
		expect(warranty).toMatchObject({ received_by: accepted, issued_by: null });
	});

	it('a delayed autosave keeps the latest payment snapshot', () => {
		const row = withPaid(item(7), { prepayment: 50_000, paid: 50_000 });
		const saved = order(7, { prepayment: 10_000, model: 'Исправлено', version: 2 });
		expect(withOrder(row, saved)).toMatchObject({
			prepayment: 50_000,
			paid: 50_000,
			model: 'Исправлено'
		});
	});

	it('all known payments become prepayment on return to work', () => {
		const row = item(7, { status_id: 4, prepayment: 10_000, paid: 50_000 });
		const returned = order(7, { status_id: 3, prepayment: 35_000, version: 2 });
		expect(withOrder(row, returned, 'open')).toMatchObject({ prepayment: 50_000, paid: 50_000 });
	});

	// The client's card takes a changed order into its row the same way.
	it('takes the order fields a row shows, the day it was received too; the client fields stay', () => {
		const row = item(7, { client_name: 'ТЕСТОВ ИВАН', received_at: '2026-11-15T10:24:00' });
		const o = order(7, {
			client_id: 999,
			received_at: '2026-11-14T09:00:00',
			issued_at: '2026-11-20T12:00:00',
			discount: 20000,
			version: 4
		});
		expect(withOrder(row, o)).toEqual({
			...row,
			received_at: '2026-11-14T09:00:00',
			issued_at: '2026-11-20T12:00:00',
			discount: 20000,
			version: 4
		});
	});
});

it('withPaid changes prepayment and paid only', () => {
	const row = item(8, { version: 3, prepayment: 2000, paid: 3000 });
	const sums = { prepayment: 4000, paid: 5000 };
	expect(withPaid(row, sums)).toEqual({ ...row, ...sums });
	expect(row.prepayment).toBe(2000);
});

describe('обновление открытого списка после сетевого приёма', () => {
	it('ждёт догрузки и сохраняет строки до прежней нижней границы, включая отмеченную', async () => {
		const { calls, fetchPage } = fakeServer();
		const list = createOrderList(fetchPage);
		list.load({ query: 'Телефон' });
		calls[0]!.answer({ items: ids(1, 100), total: 303 });
		await flush();
		list.loadMore();
		list.refresh();
		list.refresh();
		expect(calls).toHaveLength(2);
		expect(calls[1]!.signal?.aborted).toBe(false);
		calls[1]!.answer({ items: ids(101, 100), total: 303 });
		await flush();
		const previous = list.rows;
		expect(calls[2]!.q).toEqual({ query: 'Телефон', offset: 0, limit: 200 });
		calls[2]!.answer({ items: ids(0, 200), total: 304 });
		await flush();
		expect(list.rows).toBe(previous);
		expect(calls[3]!.q.offset).toBe(200);
		calls[3]!.answer({ items: [item(200)], total: 304 });
		await flush();
		expect(list.rows.map((r) => r.id)).toEqual(ids(0, 201).map((r) => r.id));
		expect(list.total).toBe(304);
	});

	it('не очищает список при временной ошибке, повторяет запрос и отдаёт приоритет новому фильтру', async () => {
		vi.useFakeTimers();
		try {
			const { calls, fetchPage } = fakeServer();
			const list = createOrderList(fetchPage);
			list.load({ query: 'первый' });
			calls[0]!.answer({ items: [item(1)], total: 1 });
			await vi.advanceTimersByTimeAsync(0);
			list.refresh();
			calls[1]!.fail(new ApiError(503, 'unavailable', 'Временно недоступно', null));
			await vi.advanceTimersByTimeAsync(0);
			expect(list.rows.map((r) => r.id)).toEqual([1]);
			await vi.advanceTimersByTimeAsync(2000);
			expect(calls).toHaveLength(3);
			list.load({ query: 'второй' });
			list.refresh();
			expect(calls[2]!.signal?.aborted).toBe(true);
			expect(calls[3]!.signal?.aborted).toBe(false);
			calls[3]!.answer({ items: [item(4)], total: 1 });
			await vi.advanceTimersByTimeAsync(0);
			expect(list.rows.map((r) => r.id)).toEqual([4]);
			expect(calls[4]!.q.query).toBe('второй');
			list.dispose();
			expect(calls[4]!.signal?.aborted).toBe(true);
		} finally {
			vi.useRealTimers();
		}
	});
});

it('после отзыва права на удалённые заказы закрывает прежние строки при обновлении', async () => {
	const { calls, fetchPage } = fakeServer();
	const list = createOrderList(fetchPage);
	list.load({ include_deleted: true });
	calls[0]!.answer({ items: [item(7)], total: 1 });
	await flush();
	list.refresh();
	calls[1]!.fail(new ApiError(403, 'forbidden', 'Недостаточно прав', null));
	await flush();
	expect(list.rows).toHaveLength(0);
	expect(list.total).toBe(0);
	expect(list.error?.status).toBe(403);
});

it('устаревшая выдача платежей не отменяет актуальное решение в списке', () => {
	const reviewed = item(7, { version: 3, settlement: settlement('review'), paid: 30_000 });
	const updated = withPaid(reviewed, {
		order_version: 2,
		paid: 50_000,
		prepayment: 0,
		settlement: settlement('collectible')
	});
	expect(updated).toEqual(reviewed);
	const active = withPaid(reviewed, {
		order_version: 3,
		paid: 60_000,
		prepayment: 0,
		settlement: settlement('settled')
	});
	expect(active.settlement?.kind).toBe('settled');
	expect(active.paid).toBe(60_000);
});
