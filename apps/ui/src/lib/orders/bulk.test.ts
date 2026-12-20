import type { ErrorBody } from '$api/ErrorBody';
import type { IssueRequest } from '$api/IssueRequest';
import type { Order } from '$api/Order';
import type { OrderPatch } from '$api/OrderPatch';
import type { StatusChange } from '$api/StatusChange';
import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { item, order } from '#lib/app/fixtures.test-helper.js';
import { onOrderPaid } from './events.js';
import {
	bulkErrorMessage,
	failureText,
	performBulk,
	runBulk,
	type BulkApi,
	type BulkRow
} from './bulk.js';

function apiError(code: 'conflict' | 'validation' | 'not_found', body: Partial<ErrorBody> = {}) {
	const messages = {
		conflict: 'Запись изменена другим пользователем',
		validation: 'Проверьте введённые данные',
		not_found: 'Заказ не найден'
	};
	const status = { conflict: 409, validation: 422, not_found: 404 }[code];
	return new ApiError(status, code, messages[code], {
		code,
		message: messages[code],
		fields: [],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: [],
		...body
	});
}

const rows = (...ids: number[]): BulkRow[] => ids.map((id) => ({ id, version: 1 }));

describe('runBulk', () => {
	it('retries a conflict once with the fresh version', async () => {
		const apply = vi.fn(async (row: BulkRow) => {
			if (row.id === 2 && row.version !== 9) throw apiError('conflict');
			return order(row.id, { version: row.version + 1 });
		});
		const getOrder = vi.fn(async (id: number) => order(id, { version: 9 }));
		const emit = vi.fn();
		const r = await runBulk(rows(1, 2), apply, { getOrder, emit });
		expect(r.done.map((o) => o.id)).toEqual([1, 2]);
		expect(r.failed).toEqual([]);
		expect(getOrder).toHaveBeenCalledExactlyOnceWith(2);
		expect(apply).toHaveBeenLastCalledWith({ id: 2, version: 9 });
		expect(emit.mock.calls.map(([o]) => [o.id, o.version])).toEqual([
			[1, 2],
			[2, 10]
		]);
	});

	it('collects failures and goes on', async () => {
		const invalid = apiError('validation');
		const apply = vi.fn(async (row: BulkRow) => {
			if (row.id === 2) throw invalid;
			return order(row.id);
		});
		const emit = vi.fn();
		const r = await runBulk(rows(1, 2, 3), apply, { getOrder: vi.fn(), emit });
		expect(r.done.map((o) => o.id)).toEqual([1, 3]);
		expect(r.failed).toEqual([{ id: 2, error: invalid }]);
		expect(emit).toHaveBeenCalledTimes(2);
	});

	it('goes one order after another', async () => {
		let inFlight = 0;
		let most = 0;
		const apply = async (row: BulkRow) => {
			inFlight += 1;
			most = Math.max(most, inFlight);
			await new Promise((r) => setTimeout(r, 1));
			inFlight -= 1;
			return order(row.id);
		};
		await runBulk(rows(1, 2, 3), apply, { getOrder: vi.fn(), emit: vi.fn() });
		expect(most).toBe(1);
	});

	it('a second conflict is a failure', async () => {
		const apply = vi.fn(async () => {
			throw apiError('conflict');
		});
		const r = await runBulk(rows(5), apply, {
			getOrder: async (id) => order(id, { version: 3 }),
			emit: vi.fn()
		});
		expect(apply).toHaveBeenCalledTimes(2);
		expect(r.failed.map((f) => [f.id, f.error.code])).toEqual([[5, 'conflict']]);
	});

	it('an order that cannot be fetched again after a conflict is a failure', async () => {
		const gone = apiError('not_found');
		const r = await runBulk(
			rows(5),
			async () => {
				throw apiError('conflict');
			},
			{
				getOrder: async () => {
					throw gone;
				},
				emit: vi.fn()
			}
		);
		expect(r.failed).toEqual([{ id: 5, error: gone }]);
	});

	it('an error that is not from the server is a failure too', async () => {
		const r = await runBulk(
			rows(5),
			async () => {
				throw new TypeError('boom');
			},
			{ getOrder: vi.fn(), emit: vi.fn() }
		);
		expect(r.failed[0]?.id).toBe(5);
		expect(r.failed[0]?.error).toBeInstanceOf(ApiError);
	});
});

describe('failure texts', () => {
	it('names the order and the reason', () => {
		const e = apiError('not_found');
		expect(failureText([{ id: 10481, error: e }])).toBe(
			'Не удалось у 1 заказа: № 10481 — Заказ не найден'
		);
	});

	it('lists a few orders and counts the rest', () => {
		const e = apiError('not_found');
		const failed = [1, 2, 3, 4, 5].map((id) => ({ id, error: e }));
		expect(failureText(failed)).toBe(
			'Не удалось у 5 заказов: № 1 — Заказ не найден; № 2 — Заказ не найден; № 3 — Заказ не найден и ещё 2'
		);
	});

	it('a validation error says which fields to fill in', () => {
		const e = apiError('validation', {
			fields: [
				{ field: 'master', code: 'required', message: 'Заполните поле' },
				{ field: 'work_done', code: 'required', message: 'Заполните поле' }
			]
		});
		expect(bulkErrorMessage(e)).toBe('заполните: мастер, выполненные работы');
		const configured = apiError('validation', {
			fields: [
				{ field: 'final_price', code: 'required_for_issue', message: 'Заполните перед выдачей' },
				{ field: 'warranty', code: 'required_for_issue', message: 'Заполните перед выдачей' }
			]
		});
		expect(bulkErrorMessage(configured)).toBe('заполните: базовая цена, гарантия');
		const other = apiError('validation', {
			fields: [{ field: 'status_id', code: 'invalid', message: 'Недопустимое значение' }]
		});
		expect(bulkErrorMessage(other)).toBe('Недопустимое значение');
	});
});

/** A server of several orders: writes check the version like mw-server does. */
function fakeServer(orders: Order[]) {
	const db = new Map(orders.map((o) => [o.id, o]));
	function write(id: number, version: number, change: (o: Order) => Order): Promise<Order> {
		const current = db.get(id);
		if (!current) return Promise.reject(apiError('not_found'));
		if (current.version !== version) return Promise.reject(apiError('conflict'));
		const next = { ...change(current), version: current.version + 1 };
		db.set(id, next);
		return Promise.resolve(next);
	}
	const api = {
		getOrder: vi.fn(async (id: number) => {
			const o = db.get(id);
			if (!o) throw apiError('not_found');
			return o;
		}),
		changeStatus: vi.fn((id: number, version: number, c: StatusChange) =>
			write(id, version, (o) => ({
				...o,
				status_id: c.status_id,
				issued_at:
					c.status_id === 4 && c.stamp_issued_at !== false
						? (o.issued_at ?? '2026-11-17T12:00:00')
						: o.issued_at
			}))
		),
		updateOrder: vi.fn((id: number, version: number, p: OrderPatch) =>
			write(id, version, (o) => ({ ...o, ...p }) as Order)
		)
	} satisfies BulkApi;
	const issue = vi.fn(async (id: number, version: number, request: IssueRequest = {}) => ({
		order: await write(id, version, (o) => ({
			...o,
			status_id: request.status_id ?? 4,
			issued_at:
				request.stamp_issued_at === false ? o.issued_at : (o.issued_at ?? '2026-11-17T12:00:00')
		})),
		replayed: false
	}));
	return { api, db, issue };
}

function harness() {
	const undo: { label: string; run: () => Promise<void> }[] = [];
	const toasts: { message: string; tone?: string }[] = [];
	return {
		undo,
		toasts,
		deps: {
			undo: { push: (label: string, run: () => Promise<void>) => void undo.push({ label, run }) },
			toast: { show: (t: { message: string; tone?: 'danger' }) => void toasts.push(t) },
			emit: vi.fn()
		}
	};
}

const statusName = (id: number) => ({ 1: 'Принят', 3: 'Готов', 4: 'Выдан' })[id] ?? '';

describe('performBulk', () => {
	it('проверяет выдачу после обрыва связи и не предлагает её отменить', async () => {
		const server = fakeServer([order(7), order(9)]);
		const h = harness();
		const issue = vi.fn(async (id: number, version: number, request: IssueRequest = {}) => {
			await server.issue(id, version, request);
			throw new ApiError(0, 'network', 'Нет связи', null);
		});
		const result = await performBulk(
			[item(7), item(9)],
			{
				kind: 'status',
				statusId: 4,
				stamp: true,
				requests: new Map([
					[7, { expected_paid: 0, payment: 10000 }],
					[9, {}]
				])
			},
			{ statusName, canClearIssuedAt: true, isIssued: (id) => id === 4 },
			{ api: server.api, issue, ...h.deps }
		);
		expect(issue).toHaveBeenCalledTimes(2);
		expect(result).toMatchObject({
			done: [],
			failed: [],
			confirmed: [
				{ id: 7, status_id: 4 },
				{ id: 9, status_id: 4 }
			]
		});
		expect(h.deps.emit.mock.calls.map(([o]) => o.id)).toEqual([7, 9]);
		expect(h.undo).toHaveLength(0);
		expect(h.toasts.map((t) => t.message)).toEqual([
			'Выдача подтверждена после обрыва связи: № 7, № 9. Проверьте раздел «Деньги» в заказах.'
		]);
	});

	it('в смешанной выдаче предлагает отменить только запрос с полученным ответом', async () => {
		const server = fakeServer([order(7), order(8), order(9)]);
		const h = harness();
		const issue = vi.fn(async (id: number, version: number, request: IssueRequest = {}) => {
			if (id === 9) throw apiError('validation');
			const receipt = await server.issue(id, version, request);
			if (id === 7) throw new ApiError(0, 'network', 'Нет связи', null);
			return receipt;
		});
		const result = await performBulk(
			[item(7), item(8), item(9)],
			{
				kind: 'status',
				statusId: 4,
				stamp: true,
				requests: new Map([
					[7, {}],
					[8, {}],
					[9, {}]
				])
			},
			{ statusName, canClearIssuedAt: true, isIssued: (id) => id === 4 },
			{ api: server.api, issue, ...h.deps }
		);
		expect(result).toMatchObject({
			done: [{ id: 8 }],
			failed: [{ id: 9 }],
			confirmed: [{ id: 7 }]
		});
		expect(h.undo).toHaveLength(1);
		await h.undo[0]!.run();
		expect(server.db.get(7)?.status_id).toBe(4);
		expect(server.db.get(8)?.status_id).toBe(1);
		expect(h.toasts.some((t) => t.message.includes('Ничего не изменено'))).toBe(false);
	});

	it.each([false, true])(
		'после обрыва связи отдельно сообщает о неизвестном результате выдачи, чтение не удалось %s',
		async (unavailable) => {
			const { api, issue } = fakeServer([order(7)]);
			const h = harness();
			issue.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
			if (unavailable)
				api.getOrder
					.mockResolvedValueOnce(order(7))
					.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
			const result = await performBulk(
				[item(7)],
				{ kind: 'status', statusId: 4, stamp: true, requests: new Map([[7, {}]]) },
				{ statusName, canClearIssuedAt: true, isIssued: (id) => id === 4 },
				{ api, issue, ...h.deps }
			);
			expect(api.getOrder).toHaveBeenCalledTimes(2);
			expect(issue).toHaveBeenCalledOnce();
			expect(result).toMatchObject({ done: [], confirmed: [], failed: [{ id: 7 }] });
			expect(result.failed[0]?.error.message).toBe(
				unavailable ? 'Итог неизвестен, проверьте заказ' : 'Нет связи'
			);
			expect(h.toasts[0]?.message.includes('Ничего не изменено')).toBe(!unavailable);
			expect(h.undo).toHaveLength(0);
		}
	);

	it('при массовой смене статуса оставляет в силе выдачу после загрузки списка', async () => {
		const { api, db } = fakeServer([
			order(1, { status_id: 4, version: 2 }),
			order(2, { status_id: 3 })
		]);
		const h = harness();
		const result = await performBulk(
			[item(1, { status_id: 3 }), item(2, { status_id: 3 })],
			{ kind: 'status', statusId: 1 },
			{ statusName, canClearIssuedAt: true, isIssued: (id) => id === 4 },
			{ api, ...h.deps }
		);
		expect(api.changeStatus).toHaveBeenCalledExactlyOnceWith(2, 1, { status_id: 1 });
		expect(result.failed.map(({ id, error }) => [id, error.message])).toEqual([
			[1, 'Статус уже изменили на другом компьютере. Проверьте заказ']
		]);
		expect(result.done.map((o) => o.id)).toEqual([2]);
		expect(db.get(1)).toMatchObject({ status_id: 4, version: 2 });
	});

	it('после приёма платежа обновляет остаток и решение по версии выданного заказа', async () => {
		const { api, issue } = fakeServer([order(1, { final_price: 10_000 })]);
		const result = order(1, {
			version: 2,
			status_id: 4,
			paid: 5_000,
			settlement: {
				kind: 'collectible',
				waiver: 0,
				buyout: 0,
				reason: '',
				decision_id: 44,
				verified_debt: 0,
				verified_paid: 0,
				can_verify: false
			}
		});
		issue.mockResolvedValueOnce({ order: result, replayed: false });
		const paid = vi.fn();
		const off = onOrderPaid(paid);
		try {
			await performBulk(
				[item(1, { final_price: 10_000 })],
				{
					kind: 'status',
					statusId: 4,
					stamp: true,
					requests: new Map([
						[1, { expected_paid: 0, payment: 5_000, settlement: { kind: 'collectible' } }]
					])
				},
				{ statusName, canClearIssuedAt: true },
				{ api, issue, ...harness().deps }
			);
			expect(paid).toHaveBeenCalledExactlyOnceWith(1, {
				paid: 5_000,
				prepayment: 0,
				order_version: 2,
				settlement: result.settlement
			});
		} finally {
			off();
		}
	});
	it('one undo puts back the status of each order', async () => {
		const { api, db, issue } = fakeServer([order(1, { status_id: 1 }), order(2, { status_id: 3 })]);
		const h = harness();
		const r = await performBulk(
			[item(1, { status_id: 1 }), item(2, { status_id: 3 })],
			{
				kind: 'status',
				statusId: 4,
				stamp: true,
				requests: new Map([
					[1, {}],
					[2, {}]
				])
			},
			{ statusName, canClearIssuedAt: true },
			{ api, issue, ...h.deps }
		);
		expect(r.done).toHaveLength(2);
		expect(issue).toHaveBeenCalledTimes(2);
		expect(issue).toHaveBeenCalledWith(1, 1, { status_id: 4, stamp_issued_at: true });
		expect(api.changeStatus).not.toHaveBeenCalled();
		expect(h.undo.map((u) => u.label)).toEqual(['Статус «Выдан» у 2 заказов']);
		expect(h.toasts).toEqual([]);
		expect(db.get(1)?.issued_at).not.toBeNull();

		await h.undo[0]!.run();
		expect(api.changeStatus).toHaveBeenCalledWith(1, 2, {
			status_id: 1,
			stamp_issued_at: false,
			undo_issue_version: 2
		});
		expect(db.get(1)).toMatchObject({ status_id: 1, issued_at: null });
		expect(db.get(2)).toMatchObject({ status_id: 3, issued_at: null });
	});

	it('undo keeps an issue date that was there before, and any date without the right', async () => {
		const { api, db, issue } = fakeServer([
			order(1, { status_id: 3, issued_at: '2020-01-10T10:00:00' }),
			order(2, { status_id: 3 })
		]);
		const h = harness();
		await performBulk(
			[item(1, { status_id: 3, issued_at: '2020-01-10T10:00:00' }), item(2, { status_id: 3 })],
			{
				kind: 'status',
				statusId: 4,
				stamp: true,
				requests: new Map([
					[1, {}],
					[2, {}]
				])
			},
			{ statusName, canClearIssuedAt: false },
			{ api, issue, ...h.deps }
		);
		await h.undo[0]!.run();
		expect(db.get(1)).toMatchObject({ status_id: 3, issued_at: '2020-01-10T10:00:00' });
		expect(db.get(2)).toMatchObject({ status_id: 3, issued_at: '2026-11-17T12:00:00' });
		expect(api.updateOrder).not.toHaveBeenCalled();
	});

	it.each([false, true])(
		'отмена сохраняет дату, введённую коллегой после массовой выдачи, с датой %s',
		async (stamp) => {
			const { api, db, issue } = fakeServer([order(1, { status_id: 3 })]);
			const h = harness();
			const result = await performBulk(
				[item(1, { status_id: 3 })],
				{ kind: 'status', statusId: 4, stamp, requests: new Map([[1, {}]]) },
				{ statusName, canClearIssuedAt: true },
				{ api, issue, ...h.deps }
			);
			const issued_at = '2026-11-18T12:00:00';
			await api.updateOrder(1, result.done[0]!.version, { issued_at });
			await h.undo[0]!.run();
			expect(db.get(1)).toMatchObject({ status_id: 3, issued_at });
			expect(api.updateOrder).toHaveBeenCalledOnce();
		}
	);

	it('показывает отменённую выдачу и отдельно сообщает об ошибке снятия даты', async () => {
		const { api, db, issue } = fakeServer([order(1, { status_id: 3 })]);
		const h = harness();
		await performBulk(
			[item(1, { status_id: 3 })],
			{ kind: 'status', statusId: 4, stamp: true, requests: new Map([[1, {}]]) },
			{ statusName, canClearIssuedAt: true },
			{ api, issue, ...h.deps }
		);
		api.updateOrder.mockRejectedValueOnce(apiError('conflict'));
		await h.undo[0]!.run();
		expect(db.get(1)?.status_id).toBe(3);
		expect(h.deps.emit).toHaveBeenLastCalledWith(db.get(1));
		expect(api.changeStatus).toHaveBeenCalledOnce();
		expect(h.toasts).toEqual([
			{ message: expect.stringMatching(/Выдачу отменили.*дату выдачи.*№ 1/), tone: 'danger' }
		]);
	});

	it('undo back to an issued status does not stamp a date it did not have', async () => {
		const { api, db } = fakeServer([order(1, { status_id: 4 })]);
		const h = harness();
		await performBulk(
			[item(1, { status_id: 4 })],
			{ kind: 'status', statusId: 3 },
			{ statusName, canClearIssuedAt: false },
			{ api, ...h.deps }
		);
		expect(db.get(1)?.status_id).toBe(3);
		await h.undo[0]!.run();
		expect(db.get(1)).toMatchObject({ status_id: 4, issued_at: null });
		expect(api.updateOrder).not.toHaveBeenCalled();
	});

	it('issue without a date sends stamp_issued_at false', async () => {
		const { api, db, issue } = fakeServer([order(1, { status_id: 3 }), order(2, { status_id: 4 })]);
		const h = harness();
		await performBulk(
			[item(1, { status_id: 3 }), item(2, { status_id: 4 })],
			{ kind: 'status', statusId: 5, stamp: false, requests: new Map([[1, {}]]) },
			{ statusName, canClearIssuedAt: true, isIssued: (id) => id === 4 },
			{ api, issue, ...h.deps }
		);
		expect(issue).toHaveBeenCalledExactlyOnceWith(1, 1, { status_id: 5, stamp_issued_at: false });
		expect(api.changeStatus).toHaveBeenCalledExactlyOnceWith(2, 1, {
			status_id: 5,
			stamp_issued_at: false
		});
		expect(db.get(1)?.issued_at).toBeNull();
		await h.undo[0]!.run();
		expect(api.changeStatus).toHaveBeenCalledWith(2, 2, { status_id: 4, stamp_issued_at: false });
	});

	it('не включает уже выданный в этот статус заказ в отмену', async () => {
		const { api, issue } = fakeServer([order(1, { status_id: 4 })]);
		const h = harness();
		const result = await performBulk(
			[item(1, { status_id: 4 })],
			{ kind: 'status', statusId: 4, stamp: true, requests: new Map() },
			{ statusName, canClearIssuedAt: true },
			{ api, issue, ...h.deps }
		);
		expect(result.done).toEqual([]);
		expect(h.undo).toEqual([]);
		expect(issue).not.toHaveBeenCalled();
		expect(api.changeStatus).not.toHaveBeenCalled();
	});

	it('master and its undo, each order back to its own master', async () => {
		const { api, db } = fakeServer([
			order(1, { master_user_id: 3 }),
			order(2, { master_user_id: null })
		]);
		const h = harness();
		await performBulk(
			[item(1, { master_user_id: 3 }), item(2, { master_user_id: null })],
			{ kind: 'master', masterId: 5, name: 'Борис' },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		expect(db.get(1)?.master_user_id).toBe(5);
		expect(db.get(2)?.master_user_id).toBe(5);
		expect(h.undo.map((u) => u.label)).toEqual(['Мастер «Борис» у 2 заказов']);
		await h.undo[0]!.run();
		expect(db.get(1)?.master_user_id).toBe(3);
		expect(db.get(2)?.master_user_id).toBe(null);
	});

	it('labels of removing the master and of the marks', async () => {
		const { api } = fakeServer([order(1, { master_user_id: 3 })]);
		const h = harness();
		const ctx = { statusName, canClearIssuedAt: true };
		const deps = { api, ...h.deps };
		await performBulk([item(1)], { kind: 'master', masterId: null, name: '' }, ctx, deps);
		await performBulk([item(1)], { kind: 'flag', flag: 'need_call', value: true }, ctx, deps);
		await performBulk([item(1)], { kind: 'flag', flag: 'need_parts', value: false }, ctx, deps);
		expect(h.undo.map((u) => u.label)).toEqual([
			'Мастер снят у 1 заказа',
			'Отметка «Позвонить» у 1 заказа',
			'Отметка «Заказать запчасть» снята у 1 заказа'
		]);
	});

	it('a mark and its undo', async () => {
		const { api, db } = fakeServer([order(1, { need_call: true }), order(2)]);
		const h = harness();
		await performBulk(
			[item(1, { need_call: true }), item(2)],
			{ kind: 'flag', flag: 'need_call', value: true },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		expect(api.updateOrder).toHaveBeenCalledWith(2, 1, { need_call: true });
		await h.undo[0]!.run();
		expect(db.get(1)?.need_call).toBe(true);
		expect(db.get(2)?.need_call).toBe(false);
	});

	it('reports the orders that failed and offers undo for the rest', async () => {
		const { api } = fakeServer([order(1)]);
		const h = harness();
		const r = await performBulk(
			[item(1), item(10481)],
			{ kind: 'master', masterId: 5, name: 'Борис' },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		expect(r.failed.map((f) => f.id)).toEqual([10481]);
		expect(h.undo.map((u) => u.label)).toEqual(['Мастер «Борис» у 1 заказа']);
		expect(h.toasts).toEqual([
			{ message: 'Не удалось у 1 заказа: № 10481 — Заказ не найден', tone: 'danger' }
		]);
	});

	it('nothing done: no undo, only the failure', async () => {
		const { api } = fakeServer([]);
		const h = harness();
		await performBulk(
			[item(7)],
			{ kind: 'master', masterId: 5, name: 'Борис' },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		expect(h.undo).toEqual([]);
		expect(h.toasts.map((t) => t.message)).toEqual(['Ничего не изменено: № 7 — Заказ не найден']);
	});

	it('undo that fails for an order says so', async () => {
		const { api, db } = fakeServer([order(1, { master_user_id: 3 })]);
		const h = harness();
		await performBulk(
			[item(1, { master_user_id: 3 })],
			{ kind: 'master', masterId: 5, name: 'Борис' },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		db.delete(1);
		await h.undo[0]!.run();
		expect(h.toasts).toEqual([
			{ message: 'Не удалось отменить у 1 заказа: № 1 — Заказ не найден', tone: 'danger' }
		]);
	});

	it('undo says which orders could not get their master back because he is disabled now', async () => {
		const { api } = fakeServer([
			order(1, { master_user_id: 3, master: 'Антон' }),
			order(2, { master_user_id: 3, master: 'Антон' }),
			order(3, { master_user_id: null })
		]);
		const h = harness();
		await performBulk(
			[item(1), item(2), item(3)],
			{ kind: 'master', masterId: 5, name: 'Борис' },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		// «Антон» was disabled meanwhile: the server refuses him as a new choice.
		const real = api.updateOrder.getMockImplementation()!;
		api.updateOrder.mockImplementation((id, version, p) =>
			p.master_user_id === 3
				? Promise.reject(
						apiError('validation', {
							fields: [
								{
									field: 'master_user_id',
									code: 'invalid',
									message: 'Мастер не найден или отключён'
								}
							]
						})
					)
				: real(id, version, p)
		);
		await h.undo[0]!.run();
		expect(h.toasts).toEqual([
			{
				message:
					'Не удалось отменить у 2 заказов: № 1 — мастер «Антон» отключён, остаётся «Борис»; № 2 — мастер «Антон» отключён, остаётся «Борис»',
				tone: 'danger'
			}
		]);
	});

	it('undo puts back what the orders had before the batch, not what the list showed', async () => {
		// The list was loaded when the master was «Антон»; meanwhile someone else made it «Виктор».
		const { api, db } = fakeServer([
			order(1, { master_user_id: 9, version: 4 }),
			order(2, { master_user_id: null, need_call: true, version: 2 })
		]);
		const h = harness();
		await performBulk(
			[item(1, { master_user_id: 3, version: 1 }), item(2, { need_call: false, version: 1 })],
			{ kind: 'master', masterId: 5, name: 'Борис' },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		expect(db.get(1)?.master_user_id).toBe(5);
		await h.undo[0]!.run();
		expect(db.get(1)?.master_user_id).toBe(9);
		expect(db.get(2)?.master_user_id).toBe(null);

		const flags = fakeServer([order(3, { need_call: true })]);
		const g = harness();
		await performBulk(
			[item(3, { need_call: false })],
			{ kind: 'flag', flag: 'need_call', value: false },
			{ statusName, canClearIssuedAt: true },
			{ api: flags.api, ...g.deps }
		);
		expect(flags.db.get(3)?.need_call).toBe(false);
		await g.undo[0]!.run();
		expect(flags.db.get(3)?.need_call).toBe(true);
	});

	it('undo of a status goes back to the status of the moment, not of the list', async () => {
		const { api, db } = fakeServer([order(1, { status_id: 3, version: 3 })]);
		const h = harness();
		await performBulk(
			[item(1, { status_id: 1 })],
			{ kind: 'status', statusId: 2 },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		await h.undo[0]!.run();
		expect(db.get(1)?.status_id).toBe(3);
	});

	it('when no order changed the text says nothing was changed', async () => {
		const { api } = fakeServer([]);
		const h = harness();
		await performBulk(
			[item(7), item(8)],
			{ kind: 'master', masterId: 5, name: 'Борис' },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		expect(h.toasts.map((t) => t.message)).toEqual([
			'Ничего не изменено: № 7 — Заказ не найден; № 8 — Заказ не найден'
		]);
	});

	it('when only some failed the text is still «Не удалось»', async () => {
		const { api } = fakeServer([order(1)]);
		const h = harness();
		await performBulk(
			[item(1), item(9)],
			{ kind: 'master', masterId: 5, name: 'Борис' },
			{ statusName, canClearIssuedAt: true },
			{ api, ...h.deps }
		);
		expect(h.toasts[0]?.message).toMatch(/^Не удалось у 1 заказа/);
	});
});

it('при массовой выдаче сверяет сумму, не повторяет платёж после конфликта и не отменяет чужую выдачу', async () => {
	const { api } = fakeServer([order(1), order(2), order(3)]);
	const h = harness();
	const issue = vi.fn(async (id: number) => {
		if (id === 1) throw apiError('conflict');
		return { order: order(id, { status_id: 4 }), replayed: id === 2 };
	});
	const requests = new Map([
		[1, { payment: 10000, expected_paid: 5000 }],
		[2, { payment: 1000, expected_paid: 0 }],
		[3, { expected_paid: 0 }]
	]);
	const result = await performBulk(
		[item(1), item(2), item(3)],
		{ kind: 'status', statusId: 4, stamp: true, requests },
		{ statusName, canClearIssuedAt: true },
		{ api, issue, ...h.deps }
	);
	expect(issue).toHaveBeenCalledTimes(3);
	expect(issue).toHaveBeenCalledWith(1, 1, {
		payment: 10000,
		expected_paid: 5000,
		stamp_issued_at: true,
		status_id: 4
	});
	expect(result.done.map((o) => o.id)).toEqual([3]);
	expect(result.failed.map((o) => o.id)).toEqual([1, 2]);
	expect(api.changeStatus).not.toHaveBeenCalled();
	await h.undo[0]!.run();
	expect(api.changeStatus).toHaveBeenCalledExactlyOnceWith(3, 1, {
		status_id: 1,
		stamp_issued_at: false,
		undo_issue_version: 1
	});
});

it('без кассы отменяет только успешную выдачу, даже после другой правки заказа', async () => {
	const { api, issue } = fakeServer([order(1), order(2)]);
	const h = harness();
	issue.mockRejectedValueOnce(apiError('validation'));
	const result = await performBulk(
		[item(1), item(2)],
		{
			kind: 'status',
			statusId: 4,
			stamp: false,
			requests: new Map([
				[1, {}],
				[2, {}]
			])
		},
		{ statusName, canClearIssuedAt: false },
		{ api, issue, ...h.deps }
	);
	expect(issue).toHaveBeenCalledTimes(2);
	expect(result.done.map((o) => o.id)).toEqual([2]);
	const issued = result.done[0]!;
	const latest = await api.updateOrder(issued.id, issued.version, {
		internal_comment: 'Уточнение'
	});
	await h.undo[0]!.run();
	expect(api.changeStatus).toHaveBeenLastCalledWith(2, latest.version, {
		status_id: 1,
		stamp_issued_at: false,
		undo_issue_version: issued.version
	});
});

it('в группе не меняет статус у заказа без решения, с уступкой или выкупом', async () => {
	const { api, issue } = fakeServer([1, 2, 3, 4].map((id) => order(id, { final_price: 10_000 })));
	const h = harness();
	const result = await performBulk(
		[1, 2, 3, 4].map((id) => item(id, { final_price: 10_000 })),
		{
			kind: 'status',
			statusId: 4,
			stamp: false,
			requests: new Map<number, IssueRequest>([
				[2, { expected_paid: 0, settlement: { kind: 'waived', reason: 'Гарантия' } }],
				[
					3,
					{
						expected_paid: 0,
						buyout: {
							amount: 400_000,
							diagnostic_price: 0,
							reason: 'Согласовано',
							master_user_id: null
						}
					}
				],
				[4, { expected_paid: 0, settlement: { kind: 'collectible' } }]
			])
		},
		{ statusName, canClearIssuedAt: false, isIssued: (id) => id === 4 },
		{ api, issue, ...h.deps }
	);
	expect(result.failed.map((f) => f.id)).toEqual([1, 2, 3]);
	expect(api.changeStatus).not.toHaveBeenCalled();
	expect(issue).toHaveBeenCalledExactlyOnceWith(4, 1, {
		status_id: 4,
		stamp_issued_at: false,
		expected_paid: 0,
		settlement: { kind: 'collectible' }
	});
});
