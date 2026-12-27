import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { setToken, clearToken } from '#lib/api/session.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { resetSession } from '#lib/app/session-reset.js';
import type { OrderPayments } from '$api/OrderPayments';
import { ApiError } from '#lib/api/client.js';
import { payment, sums } from './payments.test-helper.js';
import { createOrderPayments } from './payments.svelte.js';

const api = vi.hoisted(() => ({
	getOrder: vi.fn(),
	listOrderPayments: vi.fn(),
	orderPaymentStatus: vi.fn(),
	addOrderPayment: vi.fn(),
	removeOrderPayment: vi.fn()
}));
const events = vi.hoisted(() => ({ emitOrderPaid: vi.fn(), emitOrderChanged: vi.fn() }));
vi.mock('#lib/api/orders.js', () => api);
vi.mock('./events.js', () => events);
const input = { amount: payment.amount, received_by: payment.received_by, day: payment.day };
const network = () => new ApiError(0, 'network', 'Нет связи', null);
beforeEach(() => {
	vi.resetAllMocks();
	api.orderPaymentStatus.mockResolvedValue('unknown');
});
afterEach(() => {
	clearToken();
	localStorage.clear();
	vi.restoreAllMocks();
});

it('loads rows and sums', async () => {
	const rows = [payment, { ...payment, id: 9, stage: 'at_issue' as const }];
	api.listOrderPayments.mockResolvedValue(sums(...rows));
	const p = createOrderPayments(7);
	expect(p.loaded).toBe(false);
	const request = p.load();
	expect(p.loading).toBe(true);
	await request;
	expect(api.listOrderPayments).toHaveBeenCalledWith(7);
	expect(p.payments).toEqual(rows);
	expect([p.orderId, p.paid, p.prepayment, p.loaded, p.loading]).toEqual([
		7,
		300_000,
		150_000,
		true,
		false
	]);
});

it('a press before the answer is the same request', async () => {
	api.addOrderPayment.mockResolvedValue(sums(payment));
	const p = createOrderPayments(7);
	const first = p.add(input);
	expect(p.add(input)).toBe(first);
	expect(p.adding).toBe(true);
	await first;
	expect(api.addOrderPayment).toHaveBeenCalledTimes(1);
	expect(p.adding).toBe(false);
});

it.each(['recorded', 'removed'])(
	'сверяет ключ после обрыва и перечитывает итог %s без второй записи',
	async (result) => {
		api.orderPaymentStatus.mockResolvedValue(result);
		api.addOrderPayment.mockRejectedValue(network());
		api.listOrderPayments.mockResolvedValue(result === 'recorded' ? sums(payment) : sums());
		const state = createOrderPayments(7);
		await state.add(input);
		const key = api.addOrderPayment.mock.calls[0]![1].request_key;
		expect(api.orderPaymentStatus).toHaveBeenCalledWith(7, key);
		expect(state.paid).toBe(result === 'recorded' ? payment.amount : 0);
		expect(state.notice).toContain(result === 'recorded' ? 'сохранён' : 'отменён');
		expect(api.addOrderPayment).toHaveBeenCalledOnce();
	}
);

it('только для подтверждённого текущего действия при unknown повторяет неизменный запрос один раз', async () => {
	setToken('test-employee', false, 1);
	api.addOrderPayment.mockRejectedValueOnce(network()).mockResolvedValue(sums(payment));
	const state = createOrderPayments(7, () => 'profile-1/employee-1');
	await state.add(input);
	expect(api.orderPaymentStatus).toHaveBeenCalledOnce();
	expect(api.addOrderPayment).toHaveBeenCalledTimes(2);
	expect(api.addOrderPayment.mock.calls[1]).toEqual(api.addOrderPayment.mock.calls[0]);
	expect(state.paid).toBe(payment.amount);
});

it('при втором обрыве не повторяет платёж по кругу', async () => {
	setToken('test-employee', false, 1);
	api.addOrderPayment.mockRejectedValue(network());
	const state = createOrderPayments(7, () => 'profile-1/employee-1');
	await expect(state.add(input)).rejects.toThrow();
	expect(api.addOrderPayment).toHaveBeenCalledTimes(2);
	expect(state.paid).toBe(0);
});

it.each(['role', 'order', 'token', 'time', 'session'])(
	'не отправляет отложенный платёж при смене контекста %s',
	async (change) => {
		setToken('test-employee', false, 1);
		let profile: string | null = 'profile-1/employee-1';
		let elapsed = 0;
		vi.spyOn(performance, 'now').mockImplementation(() => elapsed);
		const state = createOrderPayments(7, () => profile);
		api.addOrderPayment.mockRejectedValue(network());
		api.orderPaymentStatus.mockImplementation(async () => {
			if (change === 'role') profile = null;
			if (change === 'order') state.detach();
			if (change === 'token') setToken('test-next', false, 1);
			if (change === 'time') elapsed = 60000;
			if (change === 'session') resetSession();
			return 'unknown';
		});
		await expect(state.add(input)).rejects.toThrow();
		expect(api.orderPaymentStatus).toHaveBeenCalledOnce();
		expect(api.addOrderPayment).toHaveBeenCalledOnce();
	}
);

it('после закрытия сохраняет только ключ для сверки в прежней мастерской и у прежнего сотрудника', async () => {
	const same = () => 'workshop-1/employee-1';
	setToken('test-employee', false, 1);
	api.addOrderPayment.mockRejectedValue(network());
	api.orderPaymentStatus.mockRejectedValueOnce(network()).mockResolvedValue('removed');
	api.listOrderPayments.mockResolvedValue(sums());
	const state = createOrderPayments(7, same);
	await expect(state.add(input)).rejects.toThrow();
	const key = api.addOrderPayment.mock.calls[0]![1].request_key;
	state.detach();
	expect(JSON.stringify(localStorage)).toContain(key);
	expect(JSON.stringify(localStorage)).not.toContain(input.received_by);
	expect(JSON.stringify(localStorage)).not.toContain(String(input.amount));
	api.orderPaymentStatus.mockClear();
	await createOrderPayments(7, () => 'workshop-1/employee-2').load();
	await createOrderPayments(7, () => 'workshop-2/employee-1').load();
	await createOrderPayments(8, same).load();
	expect(api.orderPaymentStatus).not.toHaveBeenCalled();
	const reopened = createOrderPayments(7, same);
	await reopened.load();
	expect(api.orderPaymentStatus).toHaveBeenCalledWith(7, key);
	expect(reopened.notice).toContain('отменён');
	expect(JSON.stringify(localStorage)).not.toContain(key);
	expect(api.addOrderPayment).toHaveBeenCalledOnce();
});

it('a lost connection repeats with the same key, a success takes a new one', async () => {
	api.addOrderPayment.mockRejectedValueOnce(network()).mockResolvedValue(sums(payment));
	const p = createOrderPayments(7);
	await expect(p.add(input)).rejects.toMatchObject({ code: 'network' });
	await p.add({ ...input });
	await p.add(input);
	const keys = api.addOrderPayment.mock.calls.map((c) => c[1].request_key);
	expect(keys[0]).toMatch(/^[a-z0-9-]+$/i);
	expect(keys[0]).toBe(keys[1]);
	expect(keys).toHaveLength(3);
	expect(keys[2]).toMatch(/^[a-z0-9-]+$/i);
	expect(keys[2]).not.toBe(keys[0]);
	expect(api.addOrderPayment.mock.calls[0]).toEqual([7, { ...input, request_key: keys[0] }]);
});

it.each([
	new TypeError('Ответ прерван при чтении'),
	new ApiError(504, 'internal', 'Истекло время ожидания', null)
])('retries an unconfirmed payment with its original key', async (failure) => {
	api.addOrderPayment.mockRejectedValueOnce(failure).mockResolvedValue(sums(payment));
	const state = createOrderPayments(7);
	await expect(state.add(input)).rejects.toThrow();
	await state.add(input);
	expect(api.addOrderPayment.mock.calls[1]).toEqual(api.addOrderPayment.mock.calls[0]);
});

it('a malformed success reply preserves the confirmed balance and the key', async () => {
	api.listOrderPayments.mockResolvedValue(sums());
	api.addOrderPayment.mockResolvedValueOnce({}).mockResolvedValue(sums(payment));
	const state = createOrderPayments(7);
	await state.load();
	await expect(state.add(input)).rejects.toThrow();
	expect(state.paid).toBe(0);
	expect(state.revision).toBe(0);
	await state.add(input);
	expect(api.addOrderPayment.mock.calls[1]).toEqual(api.addOrderPayment.mock.calls[0]);
});

it('changing the receiver after a lost connection takes a new key', async () => {
	api.addOrderPayment.mockRejectedValueOnce(network()).mockResolvedValue(sums(payment));
	const p = createOrderPayments(7);
	await expect(p.add(input)).rejects.toThrow();
	await p.add({ ...input, received_by: '' });
	expect(api.addOrderPayment.mock.calls[0]![1].request_key).not.toBe(
		api.addOrderPayment.mock.calls[1]![1].request_key
	);
});

it('remove of a gone payment reads the list again', async () => {
	api.removeOrderPayment.mockRejectedValue(new ApiError(404, 'not_found', '', null));
	api.listOrderPayments.mockResolvedValue(sums(payment));
	const p = createOrderPayments(7);
	const first = p.remove(9);
	expect(p.remove(9)).toBe(first);
	expect(p.isRemoving(9)).toBe(true);
	await first;
	expect(api.listOrderPayments).toHaveBeenCalledWith(7);
	expect(p.isRemoving(9)).toBe(false);
	expect(p.payments).toEqual([payment]);
	expect(p.revision).toBe(1);
});

it('revision grows on add and remove and each snapshot emits its own sums', async () => {
	api.listOrderPayments.mockResolvedValue(sums());
	api.addOrderPayment.mockResolvedValue(sums(payment));
	api.removeOrderPayment.mockResolvedValue(sums());
	const p = createOrderPayments(7);
	await p.load();
	expect(p.revision).toBe(0);
	await p.add(input);
	expect(p.revision).toBe(1);
	await p.remove(payment.id);
	expect(p.revision).toBe(2);
	expect(events.emitOrderPaid.mock.calls).toEqual([
		[7, { paid: 0, prepayment: 0, settlement: null, order_version: 1 }],
		[7, { paid: 150_000, prepayment: 150_000, settlement: null, order_version: 1, written: true }],
		[7, { paid: 0, prepayment: 0, settlement: null, order_version: 1, written: true }]
	]);
});

it('after detach a late answer changes nothing', async () => {
	let answer!: (rows: OrderPayments) => void;
	api.addOrderPayment.mockReturnValue(
		new Promise<OrderPayments>((resolve) => {
			answer = resolve;
		})
	);
	const p = createOrderPayments(7);
	const pending = p.add(input);
	p.detach();
	answer(sums(payment));
	await pending;
	expect(p.payments).toEqual([]);
	expect(p.revision).toBe(0);
	expect(events.emitOrderPaid).not.toHaveBeenCalled();
});

it('an older load cannot replace a payment just accepted or leave the block loading', async () => {
	let answer!: (rows: OrderPayments) => void;
	api.listOrderPayments.mockReturnValue(
		new Promise<OrderPayments>((resolve) => {
			answer = resolve;
		})
	);
	api.addOrderPayment.mockResolvedValue(sums(payment));
	const p = createOrderPayments(7);
	const read = p.load();
	await p.add(input);
	answer(sums());
	await read;
	expect(p.loading).toBe(false);
	expect(p.paid).toBe(150_000);
	expect(events.emitOrderPaid).toHaveBeenCalledTimes(1);
});

it('a removal waits for a preceding write so the last snapshot includes both changes', async () => {
	let answer!: (rows: OrderPayments) => void;
	api.addOrderPayment.mockReturnValue(
		new Promise<OrderPayments>((resolve) => {
			answer = resolve;
		})
	);
	api.removeOrderPayment.mockResolvedValue(sums(payment));
	const p = createOrderPayments(7);
	const taking = p.add(input);
	const removing = p.remove(9);
	expect(api.removeOrderPayment).not.toHaveBeenCalled();
	answer(sums(payment, { ...payment, id: 9 }));
	await Promise.all([taking, removing]);
	expect(p.payments).toEqual([payment]);
	expect(p.revision).toBe(2);
});

it.each([{ payment_time: '10:12:00' }, { payment_method: 'card' as const }])(
	'после обрыва отличает изменённый платёж по способу или времени',
	async (changed) => {
		api.addOrderPayment.mockRejectedValueOnce(network()).mockResolvedValue(sums(payment));
		const state = createOrderPayments(7);
		await expect(state.add(input)).rejects.toThrow();
		await state.add({ ...input, ...changed });
		expect(api.addOrderPayment.mock.calls[0]![1].request_key).not.toBe(
			api.addOrderPayment.mock.calls[1]![1].request_key
		);
	}
);

it('ручная сверка при закрытом хранилище находит отмену без повторной записи', async () => {
	api.addOrderPayment.mockRejectedValue(network());
	api.orderPaymentStatus.mockRejectedValueOnce(network()).mockResolvedValue('removed');
	api.listOrderPayments.mockResolvedValue(sums());
	const state = createOrderPayments(7);
	await expect(state.add(input)).rejects.toThrow();
	await state.load();
	expect(state.notice).toContain('отменён');
	expect(events.emitOrderPaid).toHaveBeenCalledWith(7, expect.objectContaining({ written: true }));
	expect(api.addOrderPayment).toHaveBeenCalledOnce();
});

it('смена сеанса после обрыва разрешает только сверку прежнего действия', async () => {
	setToken('test-employee', false, 1);
	api.addOrderPayment.mockRejectedValue(network());
	api.orderPaymentStatus.mockRejectedValueOnce(network()).mockResolvedValue('unknown');
	const state = createOrderPayments(7, () => 'profile-1/employee-1');
	await expect(state.add(input)).rejects.toThrow();
	setToken('test-employee-next', false, 1);
	await expect(state.add(input)).rejects.toThrow();
	expect(api.orderPaymentStatus).toHaveBeenCalledTimes(2);
	expect(api.addOrderPayment).toHaveBeenCalledOnce();
});

it('если при обновлении оплаты обнаружилась новая версия, перечитывает заказ и его клиента', async () => {
	api.listOrderPayments.mockResolvedValue({ ...sums(), order_version: 2 });
	const fresh = order(7, { version: 2, client_id: 27, final_price: 250_000 });
	api.getOrder.mockResolvedValue(fresh);
	const loadClient = vi.fn();
	const editor = {
		order: order(7),
		receive(next: typeof fresh) {
			this.order = next;
		}
	};
	const p = createOrderPayments(7, undefined, { editor, loadClient });
	await p.load();
	expect(editor.order.client_id).toBe(27);
	expect(editor.order.final_price).toBe(250_000);
	expect(loadClient).toHaveBeenCalledWith(27);
});
