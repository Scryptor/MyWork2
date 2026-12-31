import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { snapshot, resetSupport } from '#lib/support/journal.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { desktopCommand } from '#lib/platform/app.js';
import type { LabelPrinter } from '$api/LabelPrinter';
import type { LabelProfile } from '$api/LabelProfile';
import type { LabelCatalog } from '$api/LabelCatalog';
import * as api from '#lib/api/labels.js';
import { resetSession } from '#lib/app/session-reset.js';
import { nameOf, Station, availablePrinters, sendSnapshot } from './printers.svelte.js';

const large = { id: 'large', width_mm: 58, height_mm: 40 } as LabelProfile;
const small = { id: 'small', width_mm: 43, height_mm: 15 } as LabelProfile;
const printer: LabelPrinter = {
	id: 2,
	name: 'Пост',
	station: 'Стойка',
	shared: true,
	emulator: true,
	system: false,
	profile: large,
	version: 1,
	paired: true,
	paused: false,
	pending: false,
	online: true,
	status: 'Готов',
	last_seen_seconds: 0
};
it('отличает одноимённые системные принтеры по номеру карточки', () => {
	const first = { ...printer, system: true, emulator: false };
	expect(nameOf(first)).toBe('Драйвер №2 · Пост · Стойка');
	expect(nameOf({ ...first, id: 9 })).toBe('Драйвер №9 · Пост · Стойка');
});

const catalog = { profiles: [large, small] } as LabelCatalog;
afterEach(() => {
	vi.restoreAllMocks();
	leaveDesktop();
	localStorage.clear();
	resetSupport();
	resetSession();
});

it('не отправляет в диагностику ни одноразовое подтверждение, ни список подключений', async () => {
	mockIPC((cmd) => (cmd === 'thermal_prove' ? 'PRIVATE-PROOF' : [{ name: 'PRIVATE-USB' }]));
	await desktopCommand('thermal_prove', { ticket: 'PRIVATE-KEY', id: 10 });
	await desktopCommand('thermal_ports');
	await desktopCommand('thermal_queues', { token: 'PRIVATE-SESSION' });
	expect(JSON.stringify(snapshot().entries)).not.toContain('PRIVATE-');
});

it('скрывает закрытые устройства в браузере, не заменяет пропавший принтер и предлагает новый рулон', async () => {
	const privateOne = { ...printer, id: 3, shared: false };
	const list = vi.spyOn(api, 'labelPrinters').mockResolvedValue([privateOne, printer]);
	expect((await availablePrinters()).available).toEqual([printer]);
	const station = new Station(catalog);
	await station.refresh();
	station.choose(2);
	expect(station.selected?.version).toBe(1);
	list.mockResolvedValue([{ ...printer, version: 2, profile: small }]);
	await station.refresh();
	expect(station.paper).toEqual(large);
	expect(station.stale).toBe(true);
	expect(station.ready).toBe(false);
	station.acceptRoll();
	expect(station.ready).toBe(true);
	expect(station.paper).toEqual(small);
	list.mockResolvedValue([{ ...printer, id: 8 }]);
	await station.refresh();
	expect(station.id).toBe(2);
	expect(station.selected).toBeUndefined();
	expect(station.ready).toBe(false);
	station.dispose();
});

it('для личного устройства получает разовое подтверждение и при выходе не посылает задание', async () => {
	const proof = Promise.withResolvers<string>();
	const start = Promise.withResolvers<void>();
	mockIPC((cmd) => {
		if (cmd === 'thermal_prove') {
			start.resolve();
			return proof.promise;
		}
		throw new Error(cmd);
	});
	const request = vi.spyOn(api, 'submitLabel');
	const ticket = vi.spyOn(api, 'labelChallenge').mockResolvedValue('ABC');
	const job = sendSnapshot({ ...printer, shared: false }, 'preview', false);
	await start.promise;
	resetSession();
	proof.resolve('proof');
	await expect(job).rejects.toThrow();
	expect(ticket).toHaveBeenCalledWith({ id: 2, purpose: { kind: 'print', token: 'preview' } });
	expect(request).not.toHaveBeenCalled();
});

it('переход к короткой форме сохраняет рулон редактора и не подтверждает чужую смену профиля', async () => {
	const list = vi.spyOn(api, 'labelPrinters').mockResolvedValue([printer]);
	const station = new Station(catalog);
	await station.refresh();
	station.choose(2);
	station.rememberPaper('editor');
	station.usePaper(small);
	station.rememberPaper('text');
	expect(station.stale).toBe(true);
	list.mockResolvedValue([{ ...printer, version: 2 }]);
	await station.refresh();
	station.recallPaper('editor');
	expect(station.paper).toEqual(large);
	expect(station.stale).toBe(true);
	station.acceptRoll();
	station.rememberPaper('editor');
	expect(station.ready).toBe(true);
	station.recallPaper('text');
	expect(station.paper).toEqual(small);
	station.recallPaper('editor');
	expect(station.ready).toBe(true);
	station.dispose();
});

it('опрос не прерывает медленный ответ с принтерами и останавливается при закрытии', async () => {
	vi.useFakeTimers();
	const data = Promise.withResolvers<LabelPrinter[]>();
	const list = vi.spyOn(api, 'labelPrinters').mockReturnValue(data.promise);
	const station = new Station(catalog);
	try {
		const started = station.refresh();
		station.watch();
		await vi.advanceTimersByTimeAsync(11000);
		expect(list).toHaveBeenCalledTimes(1);
		data.resolve([printer]);
		await started;
		expect(station.loaded).toBe(true);
		await vi.advanceTimersByTimeAsync(5000);
		expect(list).toHaveBeenCalledTimes(2);
		station.dispose();
		await vi.advanceTimersByTimeAsync(5000);
		expect(list).toHaveBeenCalledTimes(2);
	} finally {
		data.resolve([]);
		station.dispose();
		vi.useRealTimers();
	}
});
