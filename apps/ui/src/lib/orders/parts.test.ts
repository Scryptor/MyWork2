import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { OrderParts } from '$api/OrderParts';
import { ApiError } from '#lib/api/client.js';

const api = vi.hoisted(() => ({
	listOrderParts: vi.fn(),
	addOrderPart: vi.fn(),
	returnOrderPart: vi.fn()
}));
vi.mock('#lib/api/stock.js', () => api);
const count = vi.hoisted(() => ({ refresh: vi.fn() }));
vi.mock('#lib/stock/summary.svelte.js', () => ({ stockCount: count }));

import { createOrderParts, orderCost } from './parts.svelte.js';
import { onOrderPartsChanged } from './events.js';

const part = (id: number, quantity = 2, price = 100_000) => ({
	id,
	stock_item_id: 5,
	service_point_id: null,
	item_exists: true,
	name: 'Дисплей',
	price,
	quantity,
	sum: price * quantity,
	added_by_name: 'Админ',
	added_at: '2026-11-24T10:00:00',
	legacy: false,
	places: [] as string[]
});
const parts = (...ids: number[]): OrderParts => ({
	parts: ids.map((id) => part(id)),
	total: ids.length * 200_000
});
const flush = () => new Promise((r) => setTimeout(r, 0));
const network = () => new ApiError(0, 'network', 'offline', null);

beforeEach(() => {
	vi.clearAllMocks();
});

describe('orderCost', () => {
	it('is the extra costs and the parts together, in kopecks', () => {
		expect(orderCost(50_000, 370_050)).toBe(420_050);
		expect(orderCost(0, 0)).toBe(0);
	});
});

describe('createOrderParts', () => {
	it('после списания и возврата сообщает списку об изменении себестоимости', async () => {
		const changed = vi.fn();
		const stop = onOrderPartsChanged(changed);
		try {
			api.listOrderParts.mockResolvedValueOnce(parts());
			api.addOrderPart.mockResolvedValueOnce(parts(1));
			api.returnOrderPart.mockResolvedValueOnce(parts());
			const state = createOrderParts(7);
			await state.load();
			expect(changed).not.toHaveBeenCalled();
			await state.add(5, 2);
			expect(changed).toHaveBeenCalledOnce();
			await state.giveBack(1);
			expect(changed).toHaveBeenCalledTimes(2);
		} finally {
			stop();
		}
	});

	it('reads the parts of the order', async () => {
		api.listOrderParts.mockResolvedValue(parts(1, 2));
		const p = createOrderParts(7);
		expect(p.loading).toBe(false);
		const done = p.load();
		expect(p.loading).toBe(true);
		await done;
		expect(api.listOrderParts).toHaveBeenCalledWith(7);
		expect(p.parts.map((x) => x.id)).toEqual([1, 2]);
		expect(p.total).toBe(400_000);
		expect(p.loading).toBe(false);
		expect(p.error).toBeNull();
	});

	it('keeps the error of a failed read', async () => {
		api.listOrderParts.mockRejectedValue(network());
		const p = createOrderParts(7);
		await p.load();
		expect(p.error).toBe('offline');
	});

	it('adding twice before the answer sends one request', async () => {
		let answer!: (v: OrderParts) => void;
		api.addOrderPart.mockReturnValue(new Promise<OrderParts>((r) => (answer = r)));
		const p = createOrderParts(7);
		const first = p.add(5, 2);
		const second = p.add(5, 2);
		expect(p.adding).toBe(true);
		answer(parts(1));
		await Promise.all([first, second]);
		expect(api.addOrderPart).toHaveBeenCalledTimes(1);
		expect(p.parts).toHaveLength(1);
		expect(p.adding).toBe(false);
	});

	it('a repeat after a network error keeps the key; after success a new one is made', async () => {
		api.addOrderPart
			.mockRejectedValueOnce(network())
			.mockResolvedValueOnce(parts(1))
			.mockResolvedValueOnce(parts(1, 2));
		const p = createOrderParts(7);
		await expect(p.add(5, 2)).rejects.toMatchObject({ code: 'network' });
		await p.add(5, 2);
		await p.add(5, 2);
		const keys = api.addOrderPart.mock.calls.map((c) => c[1].request_key);
		expect(keys[0]).toBe(keys[1]);
		expect(keys[2]).not.toBe(keys[0]);
		expect(api.addOrderPart.mock.calls[0]).toEqual([
			7,
			{ stock_item_id: 5, quantity: 2, request_key: keys[0] }
		]);
		expect(keys[0]).toMatch(/^[0-9a-f-]{36}$/);
	});

	it('без randomUUID повторяет списание с тем же ключом и принимает результат', async () => {
		vi.stubGlobal('crypto', { getRandomValues: crypto.getRandomValues.bind(crypto) });
		try {
			const p = createOrderParts(7);
			api.addOrderPart.mockRejectedValueOnce(network()).mockResolvedValueOnce(parts(1));
			await expect(p.add(5, 2)).rejects.toMatchObject({ code: 'network' });
			await p.add(5, 2);
			const [first, retry] = api.addOrderPart.mock.calls.map((c) => c[1].request_key);
			expect(first).toMatch(
				/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/
			);
			expect(retry).toBe(first);
			expect(p.parts).toHaveLength(1);
		} finally {
			vi.unstubAllGlobals();
		}
	});

	it('повтор после обрыва сохраняет ключ только для той же точки', async () => {
		api.addOrderPart
			.mockRejectedValueOnce(network())
			.mockRejectedValueOnce(network())
			.mockResolvedValueOnce(parts(1));
		const p = createOrderParts(7);
		await expect(p.add(5, 2, 1)).rejects.toMatchObject({ code: 'network' });
		await expect(p.add(5, 2, 1)).rejects.toMatchObject({ code: 'network' });
		await p.add(5, 2, 0);
		const [first, retry, other] = api.addOrderPart.mock.calls.map((c) => c[1]);
		expect(first.service_point_id).toBe(1);
		expect(retry).toEqual(first);
		expect(other.service_point_id).toBe(0);
		expect(other.request_key).not.toBe(first.request_key);
	});

	it('a refusal of the server drops the key', async () => {
		api.addOrderPart
			.mockRejectedValueOnce(new ApiError(422, 'validation', 'x', null))
			.mockResolvedValueOnce(parts(1));
		const p = createOrderParts(7);
		await expect(p.add(5, 2)).rejects.toBeInstanceOf(ApiError);
		await p.add(5, 2);
		const keys = api.addOrderPart.mock.calls.map((c) => c[1].request_key);
		expect(keys[0]).not.toBe(keys[1]);
	});

	it.each([
		new ApiError(408, 'unavailable', 'Превышено время ожидания', null),
		new ApiError(502, 'unavailable', 'Связь с сервером потеряна', null),
		new ApiError(500, 'internal', 'Ошибка сервера', null),
		new Error('Ответ оборвался')
	])('после неоднозначного ответа %s повтор списания передаёт тот же ключ', async (error) => {
		api.addOrderPart.mockRejectedValueOnce(error).mockResolvedValueOnce(parts(1));
		const p = createOrderParts(7);
		await expect(p.add(5, 2)).rejects.toBe(error);
		await p.add(5, 2);
		expect(api.addOrderPart.mock.calls[0]![1].request_key).toBe(
			api.addOrderPart.mock.calls[1]![1].request_key
		);
	});

	it('неполный ответ списания сохраняет прежний список и ключ запроса', async () => {
		api.listOrderParts.mockResolvedValueOnce(parts(1));
		api.addOrderPart.mockResolvedValueOnce({}).mockResolvedValueOnce(parts(1, 2));
		const p = createOrderParts(7);
		await p.load();
		await expect(p.add(5, 2)).rejects.toThrow();
		expect(p.total).toBe(200_000);
		await p.add(5, 2);
		expect(api.addOrderPart.mock.calls[0]![1].request_key).toBe(
			api.addOrderPart.mock.calls[1]![1].request_key
		);
		expect(p.total).toBe(400_000);
	});

	it.each(['add', 'giveBack'] as const)(
		'после %s старое чтение не удерживает индикатор загрузки и не меняет список',
		async (operation) => {
			const pending = Promise.withResolvers<OrderParts>();
			api.listOrderParts.mockReturnValueOnce(pending.promise);
			const save = operation === 'add' ? api.addOrderPart : api.returnOrderPart;
			save.mockResolvedValueOnce(parts(1));
			const p = createOrderParts(7);
			const done = p.load();
			expect(p.loading).toBe(true);
			if (operation === 'add') await p.add(5, 2);
			else await p.giveBack(2);
			expect(p.loading).toBe(false);
			pending.resolve(parts(2));
			await done;
			expect(p.parts.map((x) => x.id)).toEqual([1]);
			expect(p.loading).toBe(false);
		}
	);

	it('the counter «Докупить» is asked again after adding and giving back', async () => {
		api.addOrderPart.mockResolvedValue(parts(1));
		api.returnOrderPart.mockResolvedValue(parts());
		const p = createOrderParts(7);
		await p.add(5, 2);
		expect(count.refresh).toHaveBeenCalledTimes(1);
		await p.giveBack(1);
		expect(count.refresh).toHaveBeenCalledTimes(2);
		expect(p.parts).toEqual([]);
		expect(p.total).toBe(0);
	});

	it('a refused write-off does not touch the counter', async () => {
		api.addOrderPart.mockRejectedValue(new ApiError(422, 'validation', 'x', null));
		const p = createOrderParts(7);
		await expect(p.add(5, 2)).rejects.toBeInstanceOf(ApiError);
		expect(count.refresh).not.toHaveBeenCalled();
	});

	it('giving back a part that is already gone (404) reads the list again, without an error', async () => {
		api.returnOrderPart.mockRejectedValue(new ApiError(404, 'not_found', 'нет', null));
		api.listOrderParts.mockResolvedValue(parts(2));
		const p = createOrderParts(7);
		await p.giveBack(1);
		expect(api.listOrderParts).toHaveBeenCalledWith(7);
		expect(p.parts.map((x) => x.id)).toEqual([2]);
		expect(p.error).toBeNull();
		expect(count.refresh).toHaveBeenCalledTimes(1);
	});

	it('giving back fails with other errors', async () => {
		api.returnOrderPart.mockRejectedValue(network());
		const p = createOrderParts(7);
		await expect(p.giveBack(1)).rejects.toMatchObject({ code: 'network' });
		expect(api.listOrderParts).not.toHaveBeenCalled();
	});

	it('giving back twice before the answer sends one request', async () => {
		let answer!: (v: OrderParts) => void;
		api.returnOrderPart.mockReturnValue(new Promise<OrderParts>((r) => (answer = r)));
		const p = createOrderParts(7);
		const a = p.giveBack(1);
		const b = p.giveBack(1);
		answer(parts());
		await Promise.all([a, b]);
		expect(api.returnOrderPart).toHaveBeenCalledTimes(1);
	});

	it('answers that come after detach are ignored', async () => {
		let answer!: (v: OrderParts) => void;
		api.listOrderParts.mockReturnValue(new Promise<OrderParts>((r) => (answer = r)));
		const p = createOrderParts(7);
		const done = p.load();
		p.detach();
		answer(parts(1));
		await done;
		await flush();
		expect(p.parts).toEqual([]);
	});

	it('the revision grows after a write-off, a return and a return that was done already', async () => {
		api.addOrderPart.mockResolvedValue(parts(1));
		api.returnOrderPart
			.mockResolvedValueOnce(parts())
			.mockRejectedValueOnce(new ApiError(404, 'not_found', 'нет', null));
		api.listOrderParts.mockResolvedValue(parts());
		const p = createOrderParts(7);
		expect(p.revision).toBe(0);
		await p.add(5, 2);
		expect(p.revision).toBe(1);
		await p.giveBack(1);
		expect(p.revision).toBe(2);
		await p.giveBack(1);
		expect(p.revision).toBe(3);
	});

	it('a refused write-off leaves the revision', async () => {
		api.addOrderPart.mockRejectedValue(new ApiError(422, 'validation', 'x', null));
		const p = createOrderParts(7);
		await expect(p.add(5, 2)).rejects.toBeInstanceOf(ApiError);
		expect(p.revision).toBe(0);
	});
});
