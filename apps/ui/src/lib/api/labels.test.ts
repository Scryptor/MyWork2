import { afterEach, expect, it, vi } from 'vitest';
import { resetSupport, snapshot } from '#lib/support/journal.js';
import type { LabelPrinterEdit } from '$api/LabelPrinterEdit';
import {
	saveLabelPrinter,
	submitLabel,
	uploadLabelImage,
	labelIcons,
	measureLabelPhoto
} from './labels.js';

afterEach(() => {
	vi.unstubAllGlobals();
	resetSupport();
});

it('прежние способы подключения совместимы со старым сервером, драйвер требует явной поддержки', async () => {
	const send = vi.fn().mockImplementation(async () => Response.json({ id: 7 }));
	vi.stubGlobal('fetch', send);
	for (const system of [false, true]) {
		await saveLabelPrinter({ id: null, version: 0, emulator: false, system } as LabelPrinterEdit);
	}
	expect(send.mock.calls.map(([, init]) => JSON.parse(init.body))).toEqual([
		{ id: null, version: 0, emulator: false },
		{ id: null, version: 0, emulator: false, system: true }
	]);
});

it('не пишет в диагностику ключи печати, текст и исходное имя фото даже при неполном ответе', async () => {
	const send = vi
		.fn()
		.mockResolvedValueOnce(
			Response.json({ code: 'conflict', message: 'PRIVATE-TEXT' }, { status: 409 })
		)
		.mockResolvedValueOnce(new Response('PRIVATE-TOKEN'));
	vi.stubGlobal('fetch', send);
	const op = { token: 'PRIVATE-PREVIEW', request_key: 'PRIVATE-KEY', proof: 'PRIVATE-PROOF' };
	await expect(submitLabel(op)).rejects.toMatchObject({ status: 409 });
	await expect(uploadLabelImage(new File(['x'], 'PRIVATE-PHOTO.png'))).rejects.toThrow();
	expect(send).toHaveBeenCalledTimes(2);
	expect(send.mock.calls[0]![0]).toBe('/api/v1/labels/jobs');
	expect(JSON.parse(send.mock.calls[0]![1].body)).toEqual(op);
	expect(snapshot().entries.filter((e) => e.failed)).toHaveLength(2);
	expect(JSON.stringify(snapshot().entries)).not.toContain('PRIVATE-');
});

it('при пропадании ответа повторяет один запрос с тем же ключом и проверяет квитанцию', async () => {
	const send = vi
		.fn()
		.mockRejectedValueOnce(new Error('offline'))
		.mockResolvedValueOnce(Response.json({ id: 18, status: 'queued', count: 2 }));
	vi.stubGlobal('fetch', send);
	const op = { token: 'preview', request_key: 'one', proof: null };
	const j = await submitLabel(op);
	expect(j.id).toBe(18);
	expect(send.mock.calls.map((c) => JSON.parse(c[1].body))).toEqual([op, op]);
	send.mockResolvedValueOnce(Response.json({})).mockResolvedValueOnce(Response.json({ id: 0 }));
	await expect(submitLabel(op)).rejects.toThrow();
});

it('поиск отменяется, а фото передаётся только на измерение', async () => {
	const send = vi
		.fn()
		.mockResolvedValueOnce(Response.json([]))
		.mockResolvedValueOnce(Response.json({}));
	vi.stubGlobal('fetch', send);
	const controller = new AbortController();
	await labelIcons('плата', 48, controller.signal);
	const photo = new Blob(['image']);
	await measureLabelPhoto({ id: 8, version: 3 }, 90, photo);
	expect(send.mock.calls[0]![1].signal).toBe(controller.signal);
	const search = new URL(send.mock.calls[0]![0], location.href);
	expect(search.searchParams.get('query')).toBe('плата');
	expect(search.searchParams.get('offset')).toBe('48');
	expect(send.mock.calls[1]![0]).toBe('/api/v1/labels/measure?id=8&version=3&rotate=90');
	expect(send.mock.calls[1]![1].body).toBe(photo);
	expect(send.mock.calls[1]![1].headers.get('Content-Type')).toBe('application/octet-stream');
});
