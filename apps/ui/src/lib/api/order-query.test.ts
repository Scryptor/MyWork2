// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import type { ErrorBody } from '$api/ErrorBody';
import { downloadBlob } from '#lib/platform/download.js';
import { downloadOrders } from './exports.js';
import { listOrders } from './orders.js';

vi.mock('#lib/platform/download.js', () => ({ downloadBlob: vi.fn() }));

function stubFetch() {
	const fn = vi.fn<(url: string, init: RequestInit) => Promise<Response>>();
	vi.stubGlobal('fetch', fn);
	return fn;
}

afterEach(() => {
	vi.unstubAllGlobals();
	vi.clearAllMocks();
});

function refusal(message: string, status = 400) {
	return Response.json(
		{
			code: status === 403 ? 'forbidden' : 'bad_request',
			message,
			fields: [],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		} satisfies ErrorBody,
		{ status }
	);
}

const unknownSort = (field: string) =>
	`Некорректный запрос: Failed to deserialize query string: sort: unknown variant \`${field}\`, expected one of \`id\`, \`brand\`, \`final_price\``;

it.each([
	['device', 'brand'],
	['amount', 'final_price']
] as const)(
	'при отказе старого сервера сохраняет сортировку %s в списке и Excel',
	async (sort, legacy) => {
		const fn = stubFetch();
		const query = { sort, descending: true, status_ids: [3, 5] };
		const { signal } = new AbortController();
		const page = { items: [], total: 10 };
		fn.mockResolvedValueOnce(refusal(unknownSort(sort))).mockResolvedValueOnce(Response.json(page));
		await expect(listOrders({ ...query, limit: 10, offset: 10 }, signal)).resolves.toEqual(page);
		fn.mockResolvedValueOnce(refusal(unknownSort(sort))).mockResolvedValueOnce(
			new Response('xlsx', {
				headers: { 'Content-Disposition': 'attachment; filename="orders-1.xlsx"' }
			})
		);
		await downloadOrders(query);
		const filters = 'descending=true&status_ids=3&status_ids=5';
		expect(fn.mock.calls.map(([url]) => url)).toEqual([
			`/api/v1/orders?sort=${sort}&${filters}&limit=10&offset=10`,
			`/api/v1/orders?sort=${legacy}&${filters}&limit=10&offset=10`,
			`/api/v1/exports/orders?sort=${sort}&${filters}`,
			`/api/v1/exports/orders?sort=${legacy}&${filters}`
		]);
		for (const [, init] of fn.mock.calls) expect(init.method).toBe('GET');
		expect(fn.mock.calls[1]![1].signal).toBe(signal);
		expect(downloadBlob).toHaveBeenCalledExactlyOnceWith('orders-1.xlsx', expect.anything());
	}
);

it.each(['zero_expenses', 'without_master', 'without_work'] as const)(
	'при отказе от фильтра %s предлагает обновить сервер и не расширяет выборку',
	async (field) => {
		const fn = stubFetch();
		const message = `Некорректный запрос: Failed to deserialize query string: ${field}: unknown field \`${field}\`, expected one of \`sort\`, \`descending\``;
		fn.mockResolvedValueOnce(refusal(message))
			.mockResolvedValueOnce(refusal(unknownSort('amount')))
			.mockResolvedValueOnce(refusal(message));
		const query = { sort: 'amount', [field]: true } as const;
		const reason = /фильтр.*обновите сервер/i;
		await expect(listOrders(query)).rejects.toThrow(reason);
		await expect(downloadOrders(query)).rejects.toThrow(reason);
		expect(fn.mock.calls.map(([url]) => url)).toEqual([
			`/api/v1/orders?sort=amount&${field}=true`,
			`/api/v1/exports/orders?sort=amount&${field}=true`,
			`/api/v1/exports/orders?sort=final_price&${field}=true`
		]);
		expect(downloadBlob).not.toHaveBeenCalled();
	}
);

it('для новой сортировки без аналога предлагает обновить сервер', async () => {
	const fn = stubFetch().mockResolvedValueOnce(refusal(unknownSort('extra_costs')));
	await expect(listOrders({ sort: 'extra_costs' })).rejects.toThrow(/сортировк.*обновите сервер/i);
	expect(fn).toHaveBeenCalledOnce();
});

it('не повторяет запрос при других ошибках запроса, доступа и связи', async () => {
	const fn = stubFetch()
		.mockResolvedValueOnce(refusal(unknownSort('amount')))
		.mockResolvedValueOnce(refusal('Нет доступа', 403))
		.mockRejectedValueOnce(new TypeError('offline'));
	const query = { sort: 'device' } as const;
	await expect(listOrders(query)).rejects.toThrow(unknownSort('amount'));
	await expect(downloadOrders(query)).rejects.toMatchObject({ status: 403, code: 'forbidden' });
	await expect(listOrders(query)).rejects.toMatchObject({ status: 0, code: 'network' });
	expect(fn).toHaveBeenCalledTimes(3);
});

it('не повторяет отменённый запрос после ответа старого сервера', async () => {
	const controller = new AbortController();
	const fn = stubFetch().mockResolvedValueOnce(refusal(unknownSort('device')));
	const pending = listOrders({ sort: 'device' }, controller.signal);
	controller.abort();
	await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
	expect(fn).toHaveBeenCalledOnce();
});
