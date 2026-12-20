import { flushSync } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { createPagedList, type Page } from './paged-list.svelte.js';
import { toastPageFailure } from './page-failure.svelte.js';

afterEach(() => toast.clear());

it('показывает одно уведомление с повтором только при отказе догрузки', async () => {
	const error = new ApiError(503, 'internal', 'Нет связи', null);
	const fetchPage = vi
		.fn<() => Promise<Page<{ id: number }>>>()
		.mockRejectedValueOnce(error)
		.mockResolvedValueOnce({ items: [{ id: 1 }], total: 2 })
		.mockRejectedValueOnce(error)
		.mockResolvedValueOnce({ items: [{ id: 2 }], total: 2 });
	const list = createPagedList(fetchPage);
	const stop = $effect.root(() => toastPageFailure(() => list, 'Ошибка загрузки'));
	try {
		flushSync();
		list.load({});
		await vi.waitFor(() => expect(list.error).toBe(error));
		flushSync();
		expect(toast.items).toHaveLength(0);
		list.load({});
		await vi.waitFor(() => expect(list.rows).toHaveLength(1));
		list.loadMore();
		await vi.waitFor(() => expect(toast.items).toHaveLength(1));
		expect(toast.items[0]).toMatchObject({
			message: 'Ошибка загрузки: Нет связи',
			tone: 'danger',
			action: { label: 'Повторить' }
		});
		await toast.items[0]!.action!.run();
		await vi.waitFor(() => expect(list.rows).toHaveLength(2));
		expect(fetchPage).toHaveBeenCalledTimes(4);
	} finally {
		stop();
		list.dispose();
	}
});
