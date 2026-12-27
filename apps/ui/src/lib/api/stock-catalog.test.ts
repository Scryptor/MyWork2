import { afterEach, expect, it, vi } from 'vitest';
import { resetSupport, snapshot } from '#lib/support/journal.js';
import type { StockLoadBatch } from '$api/StockLoadBatch';
import type { StockLoadInput } from '$api/StockLoadInput';
import {
	applyStockLoad,
	createStockEntry,
	listStockOffers,
	previewStockLoad,
	readStockSource,
	setStockOfferLink,
	stockSuppliers,
	updateStockOffer
} from './stock-catalog.js';

afterEach(() => {
	vi.unstubAllGlobals();
	resetSupport();
});

const options = { catalog: true, stock: false, supplier: 'PRIVATE-SUPPLIER', use_price: false };
const row = { source_row: 2, name: 'PRIVATE-CELL', sku: '0012' };
const input: StockLoadInput = { options, rows: [row] };
const batch: StockLoadBatch = {
	options,
	load_id: 'group',
	request_key: 'PRIVATE-KEY',
	batch_no: 1,
	batch_count: 1,
	rows: [
		{
			row: { ...row, choice: { offer: 'insert', stock: 'skip', category: 'none' } },
			token: 'PRIVATE-TOKEN'
		}
	]
};
const entry = {
	item: {
		category_id: null,
		name: 'Запчасть',
		device_type: '',
		part_type: '',
		brand: '',
		model: '',
		compatibility: [],
		color: '',
		note: '',
		quantity: 0,
		price: 0,
		restock_threshold: 0,
		place: null
	},
	request_key: 'PRIVATE-KEY',
	offer: { id: 4, version: 2 }
};
const summary = {
	selected: 1,
	insert_offers: 1,
	update_offers: 0,
	create_items: 0,
	link_existing: 0,
	skipped: 0,
	empty: 0
};

function transport() {
	const send = vi.fn<(url: string, init: RequestInit) => Promise<Response>>(async () =>
		Response.json({})
	);
	vi.stubGlobal('fetch', send);
	return send;
}

it('поиск и запись передают запросы в JSON, версию предложения и явно пустые значения', async () => {
	const send = transport();
	const query = { query: 'PRIVATE-CELL', supplier: 'PRIVATE-SUPPLIER', limit: 10, offset: 0 };
	const link = { version: 7, target: { id: 3, version: 1 } };
	const answer = { summary, rows: [{ source_row: 2, offer_id: 4, item_id: null }] };
	const signal = new AbortController().signal;
	await listStockOffers(query, signal);
	await stockSuppliers(signal);
	await updateStockOffer(4, 6, { price: null });
	await setStockOfferLink(4, link);
	await setStockOfferLink(4, { version: 8, target: null });
	send.mockResolvedValueOnce(Response.json({ id: 11 }));
	expect(await createStockEntry(entry)).toEqual({ id: 11 });
	send.mockResolvedValueOnce(
		Response.json({ summary, rows: [{ source_row: 2, status: 'ready' }] })
	);
	await previewStockLoad(input, signal);
	send.mockResolvedValueOnce(Response.json(answer));
	expect(await applyStockLoad(batch)).toEqual(answer);
	expect(
		send.mock.calls.map(([url, init]) => [
			init.method,
			url,
			init.body === undefined ? undefined : JSON.parse(String(init.body))
		])
	).toEqual([
		['POST', '/api/v1/stock/catalog/search', query],
		['GET', '/api/v1/stock/catalog/suppliers', undefined],
		['PATCH', '/api/v1/stock/catalog/4?version=6', { price: null }],
		['PUT', '/api/v1/stock/catalog/4/link', link],
		['PUT', '/api/v1/stock/catalog/4/link', { version: 8, target: null }],
		['POST', '/api/v1/stock/entries', entry],
		['POST', '/api/v1/stock/load/preview', input],
		['POST', '/api/v1/stock/load/apply', batch]
	]);
	for (const [, init] of send.mock.calls) {
		if (init.body !== undefined)
			expect(new Headers(init.headers).get('content-type')).toBe('application/json');
	}
	for (const i of [0, 1, 6]) expect(send.mock.calls[i]![1].signal).toBe(signal);
	expect(snapshot().entries.length).toBeGreaterThan(0);
	expect(JSON.stringify(snapshot().entries)).not.toContain('PRIVATE-');
});

it('отправляет безымянные байты, в адресе остаются только параметры разбора', async () => {
	const send = transport();
	const file = new File(['Плата;0012'], 'PRIVATE-FILE.csv', { type: 'text/csv' });
	const data = {
		format: 'csv',
		delimiter: 'semicolon',
		encoding: 'windows1251',
		name: file.name
	} as const;
	await readStockSource(data, file);
	const [url, request] = send.mock.calls[0]!;
	const address = new URL(url, 'http://localhost');
	expect(address.pathname).toBe('/api/v1/stock/load/read');
	expect(Object.fromEntries(address.searchParams)).toEqual({
		format: 'csv',
		delimiter: 'semicolon',
		encoding: 'windows1251'
	});
	expect(request.method).toBe('POST');
	expect(new Headers(request.headers).get('content-type')).toBe('application/octet-stream');
	expect(request.body).toBeInstanceOf(Blob);
	expect(request.body).not.toBeInstanceOf(File);
	expect((request.body as Blob).size).toBe(file.size);
	await readStockSource({ format: 'xlsx', sheets_only: true }, file);
	await readStockSource({ format: 'xlsx', sheet: 0 }, file);
	expect(send.mock.calls[1]![0]).toBe('/api/v1/stock/load/read?format=xlsx&sheets_only=true');
	expect(send.mock.calls[2]![0]).toBe('/api/v1/stock/load/read?format=xlsx&sheet=0');
	expect(JSON.stringify(snapshot().entries)).not.toContain('PRIVATE-');
});

it('можно отменить чтение и проверку при смене источника', async () => {
	const send = transport();
	send.mockImplementation(
		async (_url, init) =>
			new Promise<Response>((_resolve, reject) =>
				init.signal?.addEventListener('abort', () =>
					reject(new DOMException('Отмена', 'AbortError'))
				)
			)
	);
	const controller = new AbortController();
	const reading = readStockSource({ format: 'paste' }, new Blob(['Плата']), controller.signal);
	const checking = previewStockLoad(input, controller.signal);
	expect(send.mock.calls.map(([, init]) => init.signal)).toEqual([
		controller.signal,
		controller.signal
	]);
	controller.abort();
	await expect(reading).rejects.toMatchObject({ name: 'AbortError' });
	await expect(checking).rejects.toMatchObject({ name: 'AbortError' });
	expect(snapshot().entries).toHaveLength(0);
});

it('не подтверждает запись при обрыве или неполном ответе', async () => {
	const send = transport();
	for (const response of [new Response('{"id":'), Response.json({}), Response.json({ id: 0 })]) {
		send.mockResolvedValueOnce(response);
		await expect(createStockEntry(entry)).rejects.toThrow();
	}
	send.mockResolvedValueOnce(Response.json({ summary, rows: [] }));
	await expect(applyStockLoad(batch)).rejects.toThrow();
});

it('технический журнал не получает фрагменты ответа при ошибках JSON и отказе сервера', async () => {
	const send = transport();
	send.mockResolvedValueOnce(new Response('PRIVATE-CELL'));
	await expect(createStockEntry(entry)).rejects.toThrow();
	send.mockResolvedValueOnce(
		Response.json({ code: 'bad_request', message: 'PRIVATE-KEY' }, { status: 400 })
	);
	await expect(applyStockLoad(batch)).rejects.toMatchObject({ status: 400, code: 'bad_request' });
	const failures = snapshot().entries.filter((e) => e.failed);
	expect(failures).toHaveLength(2);
	expect(failures[1]?.message).toContain('HTTP 400');
	expect(JSON.stringify(failures)).not.toContain('PRIVATE-');
});

it('принимает подтверждение только с номерами записанных строк и их идентификаторами', async () => {
	const send = transport();
	for (const result of [
		{ source_row: 3, offer_id: 7, item_id: null },
		{ source_row: 2 },
		{ source_row: 2, offer_id: null, item_id: null },
		{ source_row: 2, offer_id: 0, item_id: null }
	]) {
		send.mockResolvedValueOnce(Response.json({ summary, rows: [result] }));
		await expect(applyStockLoad(batch)).rejects.toThrow();
	}
});
