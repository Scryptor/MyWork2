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
