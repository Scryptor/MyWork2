// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import { request } from '#lib/api/client.js';
import { createPagedList, type Paged } from './paged-list.svelte.js';

afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

it('после обрыва чтения обновляет список через секунду', async () => {
	vi.useFakeTimers();
	const fetch = vi
		.fn()
		.mockResolvedValueOnce(Response.json({ items: [{ id: 1 }], total: 1 }))
		.mockResolvedValueOnce(
			new Response(
				new ReadableStream({
					start(controller) {
						controller.error(new TypeError('Обрыв'));
					}
				})
			)
		)
		.mockResolvedValueOnce(Response.json({ items: [{ id: 2 }], total: 1 }));
	vi.stubGlobal('fetch', fetch);
	const list = createPagedList<{ id: number }, Paged>((query, signal) =>
		request('GET', '/orders', { query: { ...query }, signal })
	);
	try {
		list.load({});
		await vi.advanceTimersByTimeAsync(0);
		expect(list.rows).toEqual([{ id: 1 }]);
		list.refresh();
		await vi.advanceTimersByTimeAsync(999);
		expect(fetch).toHaveBeenCalledTimes(2);
		expect(list.rows).toEqual([{ id: 1 }]);
		await vi.advanceTimersByTimeAsync(1);
		expect(fetch).toHaveBeenCalledTimes(3);
		expect(list.rows).toEqual([{ id: 2 }]);
	} finally {
		list.dispose();
	}
});

it('при сдвиге строки между страницами обновления показывает её один раз в последней версии', async () => {
	const items = Array.from({ length: 600 }, (_, i) => ({ id: i + 1, version: 1 }));
	const fetchPage = vi
		.fn()
		.mockResolvedValueOnce({ items, total: 600 })
		.mockResolvedValueOnce({ items: items.slice(0, 500), total: 600 })
		.mockResolvedValueOnce({
			items: [{ id: 500, version: 2 }, ...items.slice(500, 599)],
			total: 600
		});
	const list = createPagedList<{ id: number; version: number }, Paged>(fetchPage);
	try {
		list.load({});
		await vi.waitFor(() => expect(list.rows).toHaveLength(600));
		list.refresh();
		await vi.waitFor(() => expect(list.rows).toHaveLength(599));
		expect(fetchPage.mock.calls[2]?.[0]).toEqual({ offset: 500, limit: 100 });
		expect(list.rows.filter((item) => item.id === 500)).toEqual([{ id: 500, version: 2 }]);
	} finally {
		list.dispose();
	}
});
