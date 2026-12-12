import { afterEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import { openOrderFiles } from './work-files.svelte.js';

afterEach(() => {
	resetSession();
	vi.unstubAllGlobals();
});

it('в двух окнах одного заказа видны изменения каталога, запоздалый список не воскрешает удалённый файл', async () => {
	const stale = Promise.withResolvers<Response>();
	const board = { name: 'board.bin', directory: false, size: 2 };
	const sub = { name: 'images', directory: true, size: 0 };
	const sent = vi
		.fn()
		.mockReturnValueOnce(stale.promise)
		.mockResolvedValueOnce(Response.json([board]))
		.mockResolvedValueOnce(Response.json(sub))
		.mockResolvedValueOnce(new Response(null, { status: 204 }))
		.mockResolvedValueOnce(Response.json([sub]));
	vi.stubGlobal('fetch', sent);
	const first = openOrderFiles(51);
	const dialog = openOrderFiles(51);
	await vi.waitFor(() => expect(dialog.files).toEqual([board]));
	await dialog.create('images');
	expect(first.files).toEqual([board, sub]);
	await dialog.remove(board.name);
	stale.resolve(Response.json([board]));
	await vi.waitFor(() => expect(first.files).toEqual([sub]));
	expect(dialog.files).toEqual([sub]);
	first.detach();
	dialog.detach();
});

it('очередь запоминает папку назначения даже при переходе в другую подпапку и заказ', async () => {
	const upload = Promise.withResolvers<Response>();
	const sent: string[] = [];
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string, init: RequestInit) => {
			if (init.method !== 'POST') return Response.json([]);
			sent.push(url);
			return sent.length === 1
				? upload.promise
				: Response.json({ name: 't/b.bin', size: 1, directory: false });
		})
	);
	const first = openOrderFiles(9);
	first.add([new File(['a'], 'a.bin')], 's');
	first.add([new File(['b'], 'b.bin')], 't');
	first.detach();
	const other = openOrderFiles(10);
	expect(other.pending).toHaveLength(0);
	const again = openOrderFiles(9);
	expect(again.pending).toHaveLength(2);
	upload.resolve(Response.json({ name: 's/a.bin', size: 1, directory: false }));
	await vi.waitFor(() => expect(again.pending).toHaveLength(0));
	expect(sent).toEqual([
		'/api/v1/orders/9/files?name=s%2Fa.bin',
		'/api/v1/orders/9/files?name=t%2Fb.bin'
	]);
	other.detach();
	again.detach();
});
