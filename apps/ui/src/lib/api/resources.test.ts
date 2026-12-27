// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import { listClients, mergeClients, similarClients, updateClient } from './clients.js';
import {
	changeStatus,
	createOrder,
	handoffPeople,
	issueOrder,
	orderValues,
	listOrders
} from './orders.js';
import {
	createStockItem,
	postStockOperation,
	stockDeviceValues,
	updateStockItem
} from './stock.js';

function stubFetch() {
	const fn = vi.fn(async () => new Response('{}', { status: 200 }));
	vi.stubGlobal('fetch', fn);
	return fn;
}
const call = (fn: ReturnType<typeof stubFetch>) =>
	fn.mock.calls[0] as unknown as [string, RequestInit];

afterEach(() => vi.unstubAllGlobals());

it('passes the version as a query parameter', async () => {
	const fn = stubFetch();
	await changeStatus(5, 3, { status_id: 2 });
	const [url, init] = call(fn);
	expect(url).toBe('/api/v1/orders/5/status?version=3');
	expect(init.method).toBe('POST');
	expect(init.body).toBe('{"status_id":2}');
});

it('lists orders with repeated status ids', async () => {
	const fn = stubFetch();
	await listOrders({ status_ids: [1, 2], limit: 10 });
	expect(call(fn)[0]).toBe('/api/v1/orders?status_ids=1&status_ids=2&limit=10');
});

it('получает участников приёмов и выдач из заказов, передаёт два независимых фильтра', async () => {
	const fn = stubFetch();
	const { signal } = new AbortController();
	await handoffPeople(signal);
	expect(call(fn)[0]).toBe('/api/v1/orders/handoff-people');
	expect(call(fn)[1].signal).toBe(signal);
	fn.mockClear();
	await listOrders({ receiver: '5', issuer: 'open' });
	expect(call(fn)[0]).toBe('/api/v1/orders?receiver=5&issuer=open');
});

it('запрашивает бренды склада или модели выбранного бренда и передаёт отмену', async () => {
	const fn = stubFetch();
	await stockDeviceValues({ query: 'No' });
	expect(call(fn)[0]).toBe('/api/v1/stock/device-values?query=No');
	fn.mockClear();
	const { signal } = new AbortController();
	await stockDeviceValues({ query: 'A+5', brand: 'A & B' }, signal);
	const [url, init] = call(fn);
	expect(url).toBe('/api/v1/stock/device-values?query=A%2B5&brand=A+%26+B');
	expect(init.method).toBe('GET');
	expect(init.signal).toBe(signal);
});

it('опускает пустую совместимость только при создании позиции, оставляет пары и очистку', async () => {
	const fn = stubFetch();
	const data = {
		category_id: null,
		name: 'Разъём',
		device_type: '',
		part_type: '',
		brand: '',
		model: '',
		color: '',
		note: '',
		quantity: 3,
		price: 500,
		restock_threshold: 1,
		place: null
	};
	await createStockItem({ ...data, compatibility: [] });
	expect(JSON.parse(String(call(fn)[1].body))).toEqual(data);
	fn.mockClear();
	const compatibility = [{ brand: 'Кит', model: 'M1' }];
	await createStockItem({ ...data, compatibility });
	expect(JSON.parse(String(call(fn)[1].body))).toEqual({ ...data, compatibility });
	fn.mockClear();
	await updateStockItem(7, 2, { compatibility: [] });
	expect(call(fn)[1].body).toBe('{"compatibility":[]}');
});

it('skips the brand when it is not given', async () => {
	const fn = stubFetch();
	await orderValues('model', 'ip');
	expect(call(fn)[0]).toBe('/api/v1/orders/values?field=model&query=ip');
});

it('edits a client with its version; similar and merge have their own paths', async () => {
	const fn = stubFetch();
	await updateClient(7, 4, { phones: [{ phone: '79211234567', note: 'жена' }] });
	expect(call(fn)[0]).toBe('/api/v1/clients/7?version=4');
	expect(call(fn)[1].method).toBe('PATCH');
	expect(call(fn)[1].body).toBe('{"phones":[{"phone":"79211234567","note":"жена"}]}');
	fn.mockClear();
	await similarClients(7);
	expect(call(fn)[0]).toBe('/api/v1/clients/7/similar');
	fn.mockClear();
	await mergeClients({
		target_id: 7,
		target_version: 4,
		sources: [{ id: 8, version: 1 }],
		full_name: 'Тестова Анна',
		address: '',
		note: '',
		source: '',
		blacklisted: false,
		drop_phones: []
	});
	expect(call(fn)[0]).toBe('/api/v1/clients/merge');
	expect(call(fn)[1].method).toBe('POST');
	fn.mockClear();
	await listClients({ query: 'ив', sort: 'orders_count', descending: true, limit: 100, offset: 0 });
	expect(call(fn)[0]).toBe(
		'/api/v1/clients?query=%D0%B8%D0%B2&sort=orders_count&descending=true&limit=100&offset=0'
	);
});

it('createOrder tells a replayed answer (X-MW-Replayed: 1) from a first one', async () => {
	const answer = (headers: Record<string, string>) =>
		vi.fn(async () => new Response('{"id":5}', { status: 201, headers }));
	vi.stubGlobal('fetch', answer({}));
	await expect(createOrder({} as never)).resolves.toEqual({ order: { id: 5 }, replayed: false });
	vi.stubGlobal('fetch', answer({ 'X-MW-Replayed': '1' }));
	await expect(createOrder({} as never)).resolves.toEqual({ order: { id: 5 }, replayed: true });
});

it.each([false, true])(
	'выдача читает признак повтора в ответе 200, повтор %s',
	async (replayed) => {
		const headers = new Headers();
		if (replayed) headers.set('x-mw-replayed', '1');
		const fn = vi.fn(async () => new Response('{"id":5}', { status: 200, headers }));
		vi.stubGlobal('fetch', fn);
		await expect(issueOrder(5, 3, { payment: 10000 })).resolves.toEqual({
			order: { id: 5 },
			replayed
		});
		const [url, init] = call(fn);
		expect(url).toBe('/api/v1/orders/5/issue?version=3');
		expect(init.method).toBe('POST');
		expect(init.body).toBe('{"payment":10000}');
	}
);

const reverse = {
	request_key: 'one-request',
	version: 1,
	note: 'Выбрана не та точка',
	operation: { kind: 'reverse', operation_id: 10 }
} as const;

it('отправляет команду отмены и принимает следующую версию той же позиции', async () => {
	const fn = stubFetch();
	const item = { id: 7, version: 2 };
	fn.mockResolvedValueOnce(Response.json(item));
	await expect(postStockOperation(7, reverse)).resolves.toEqual(item);
	const [url, init] = call(fn);
	expect(url).toBe('/api/v1/stock/7/operations');
	expect(init.method).toBe('POST');
	expect(JSON.parse(String(init.body))).toEqual(reverse);
});

it.each([{}, { id: 6, version: 3 }, { id: 7, version: 1 }, { id: 7 }, { id: 7, version: 2.5 }])(
	'не принимает неподтверждённую складскую операцию при HTTP 200 с %j',
	async (answer) => {
		const fn = stubFetch();
		fn.mockResolvedValueOnce(Response.json(answer));
		await expect(postStockOperation(7, reverse)).rejects.toThrow();
	}
);
