import { it, expect, afterEach, vi } from 'vitest';
import { mockIPC } from '@tauri-apps/api/mocks';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import type { LabelPrinter } from '$api/LabelPrinter';
import type { LabelPreview } from '$api/LabelPreview';
import type { LabelJob } from '$api/LabelJob';
import {
	automaticSticker,
	autoPrintFor,
	rememberRoute,
	routeFor,
	documentSource,
	stockSource
} from './routing.svelte.js';
import * as api from '#lib/api/labels.js';
import { resetSession } from '#lib/app/session-reset.js';

const a = { scope: 'first', user: 4 };
const printer = {
	id: 3,
	version: 6,
	profile: { width_mm: 58, height_mm: 40 },
	shared: true,
	paired: true,
	online: true
} as LabelPrinter;
afterEach(() => {
	resetSession();
	vi.restoreAllMocks();
	leaveDesktop();
	localStorage.clear();
});
it('автопечать можно включить только после подключения и проверки принтера', () => {
	mockIPC(() => []);
	for (const state of [{ paired: false }, { online: false }, { paused: true }, { pending: true }]) {
		rememberRoute(a, { ...printer, system: true, ...state }, true);
		expect(routeFor(a)).toMatchObject({ id: 3, automatic: false });
	}
	rememberRoute(a, { ...printer, system: true }, true);
	expect(autoPrintFor(a)).toBe(true);
});
it('согласие на автопечать разделено по базе, сотруднику, устройству и выбранному принтеру', () => {
	expect(routeFor(a)).toBeNull();
	rememberRoute(a, printer, false);
	expect(autoPrintFor(a)).toBe(false);
	mockIPC(() => []);
	expect(autoPrintFor(a)).toBe(false);
	rememberRoute(a, printer, true);
	expect(autoPrintFor(a)).toBe(true);
	expect(autoPrintFor({ ...a, user: 9 })).toBe(false);
	expect(autoPrintFor({ ...a, scope: 'other' })).toBe(false);
	expect(autoPrintFor({ ...a, user: 0 })).toBe(false);
	leaveDesktop();
	expect(autoPrintFor(a)).toBe(false);
	mockIPC(() => []);
	rememberRoute(a, { ...printer, id: 7 }, false);
	expect(autoPrintFor(a)).toBe(false);
	rememberRoute(a, null, false);
	expect(routeFor(a)).toBeNull();
});
it('карточка позиции передаёт только артикул. Ячейка, шкаф и заказ сохраняют выбор страниц', () => {
	expect(stockSource(51)).toEqual({
		kind: 'stock',
		item_id: 51,
		price: null,
		place: null,
		portrait: false
	});
	expect(documentSource('sticker', { orderId: 5 })).toEqual({
		kind: 'orders',
		order_ids: [5],
		pages: '',
		portrait: false
	});
	expect(documentSource('cell_sticker', { rackId: 7, shelf: 1, cell: 3 })).toEqual({
		kind: 'cells',
		rack_id: 7,
		shelf: 1,
		cell: 3,
		pages: '',
		portrait: false
	});
	expect(documentSource('cell_sticker', { rackId: 7 }, '2-4')).toMatchObject({
		kind: 'cells',
		shelf: null,
		cell: null,
		pages: '2-4'
	});
	expect(documentSource('calibration', {})).toBeNull();
	expect(documentSource('sticker', {})).toBeNull();
	expect(documentSource('issue_act', { orderId: 5 })).toBeNull();
});
it('автопечать не переключается на другой принтер и останавливается перед отправкой при смене сеанса', async () => {
	mockIPC(() => []);
	rememberRoute(a, printer, true);
	const captured = routeFor(a)!;
	const list = vi.spyOn(api, 'labelPrinters').mockResolvedValue([{ ...printer, id: 2 }]);
	const draw = vi
		.spyOn(api, 'previewLabel')
		.mockResolvedValue({ token: 'one', blockers: [], warnings: [] } as unknown as LabelPreview);
	const send = vi
		.spyOn(api, 'submitLabel')
		.mockResolvedValue({ id: 6, count: 2, status: 'queued' } as LabelJob);
	await expect(automaticSticker(captured, 88, 2)).rejects.toThrow();
	expect(draw).not.toHaveBeenCalled();
	list.mockResolvedValue([{ ...printer, version: 7 }]);
	await expect(automaticSticker(captured, 88, 2)).rejects.toThrow();
	expect(draw).not.toHaveBeenCalled();
	list.mockResolvedValue([printer]);
	await automaticSticker(captured, 88, 2);
	expect(draw.mock.calls[0]?.[0]).toMatchObject({
		printer: { id: 3, version: 6 },
		copies: 2,
		source: { kind: 'orders', order_ids: [88] }
	});
	expect(send).toHaveBeenCalledTimes(1);
	draw.mockImplementationOnce(async () => {
		resetSession();
		return { token: 'old', blockers: [], warnings: [] } as unknown as LabelPreview;
	});
	await expect(automaticSticker(captured, 99, 2)).rejects.toThrow();
	expect(send).toHaveBeenCalledTimes(1);
});
