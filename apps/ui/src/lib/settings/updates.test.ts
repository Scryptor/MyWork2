import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { setToken, clearToken } from '#lib/api/session.js';
import { trackQueue } from '#lib/app/session-reset.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import type { UpdateStatus } from '#lib/platform/updates.js';
import { createUpdates } from './updates.svelte.js';

const release = {
	version: '0.1.1',
	notes: '## Главное\n- Печать',
	url: 'https://github.com/Scryptor/MyWork2/releases/tag/v0.1.1',
	size: 4096
};

function desktop(over: Partial<UpdateStatus> = {}) {
	const info: UpdateStatus = {
		current: '0.1.0',
		installed: null,
		interrupted: null,
		history: [],
		manual: null,
		platform: 'linux',
		mode: 'local',
		...over
	};
	const commands = {
		update_status: vi.fn().mockResolvedValue(info),
		check_update: vi.fn().mockResolvedValue(release),
		download_update: vi.fn().mockResolvedValue(undefined),
		update_progress: vi.fn().mockResolvedValue({ received: 1024, total: 4096 }),
		install_update: vi.fn().mockResolvedValue(undefined),
		prepare_manual_update: vi.fn().mockResolvedValue('/data/backups/test')
	};
	mockIPC((cmd, args) => commands[cmd as keyof typeof commands](args));
	return { ...commands, info };
}

afterEach(() => {
	vi.useRealTimers();
	leaveDesktop();
	localStorage.clear();
	clearToken();
});

it('в браузере не обращается к Tauri', async () => {
	const u = createUpdates();
	await u.start();
	await u.check();
	expect(u.status).toBeNull();
	expect(u.error).toBeNull();
});

it('проверяет один раз в сутки, заранее скачивает, не устанавливает без согласия', async () => {
	vi.useFakeTimers();
	const api = desktop();
	const u = createUpdates();
	await Promise.all([u.start(), u.start()]);
	expect(api.check_update).toHaveBeenCalledExactlyOnceWith({ preview: false });
	expect(api.download_update).toHaveBeenCalledExactlyOnceWith({ version: release.version });
	expect(api.install_update).not.toHaveBeenCalled();
	expect(u.ready).toBe(true);
	expect(u.notice).toEqual(release.version);
	u.dismissNotice();
	expect(u.notice).toBeNull();
	const restarted = createUpdates();
	await restarted.start();
	expect(api.check_update).toHaveBeenCalledTimes(1);
	expect(restarted.notice).toBeNull();
	expect(restarted.release?.version).toBe(release.version);
	expect(restarted.ready).toBe(false);
	await restarted.download();
	expect(api.check_update).toHaveBeenCalledTimes(2);
	expect(api.download_update).toHaveBeenCalledTimes(2);
	vi.advanceTimersByTime(86400000);
	await createUpdates().start();
	expect(api.check_update).toHaveBeenCalledTimes(3);
});

it.each(['с ошибкой', 'с той же версией'])(
	'фоновая проверка %s не теряет скачанный пакет',
	async (result) => {
		vi.useFakeTimers();
		const api = desktop();
		const u = createUpdates();
		const stop = u.watch(() => false);
		try {
			await vi.advanceTimersByTimeAsync(0);
			expect(u.ready).toBe(true);
			if (result === 'с ошибкой') api.check_update.mockRejectedValueOnce(new Error('Нет связи'));
			else api.check_update.mockResolvedValueOnce({ ...release, ready: true });
			await vi.advanceTimersByTimeAsync(86400000);
			expect(api.check_update).toHaveBeenCalledTimes(2);
			expect(u.ready).toBe(true);
			expect(u.checked).toBe(true);
			expect(u.release).toEqual(release);
			expect(JSON.parse(localStorage.getItem('mw.updates')!).release).toEqual(release);
			expect(api.download_update).toHaveBeenCalledTimes(1);
			await u.install(true);
			expect(api.install_update).toHaveBeenCalledOnce();
		} finally {
			stop();
		}
	}
);

it('после смены канала старое предложение исчезает. Выбор канала и отключение загрузки остаются при перезапуске', async () => {
	const api = desktop();
	const u = createUpdates();
	await u.start();
	u.setAutomatic(false);
	u.setPreview(true);
	expect(u.release).toBeNull();
	expect(u.ready).toBe(false);
	expect(u.notice).toBeNull();
	await u.install(true);
	expect(api.install_update).not.toHaveBeenCalled();
	const restarted = createUpdates();
	await restarted.start();
	expect(restarted.automatic).toBe(false);
	expect(restarted.preview).toBe(true);
	expect(api.check_update).toHaveBeenLastCalledWith({ preview: true });
	expect(api.download_update).toHaveBeenCalledTimes(1);
	await restarted.check();
	expect(api.check_update).toHaveBeenCalledTimes(3);
	await restarted.download();
	expect(api.download_update).toHaveBeenCalledTimes(2);
});

it('показывает прогресс. При отказе проверки подписи установку предложить нельзя', async () => {
	vi.useFakeTimers();
	const api = desktop();
	const u = createUpdates();
	let reject!: (e: string) => void;
	api.download_update.mockReturnValueOnce(new Promise((_, no) => (reject = no)));
	const start = u.start();
	await vi.advanceTimersByTimeAsync(1500);
	expect(u.progress).toEqual({ received: 1024, total: 4096 });
	reject('Подпись не совпадает');
	await start;
	expect(u.error).toBe('Подпись не совпадает');
	expect(u.ready).toBe(false);
	await u.install(true);
	expect(api.install_update).not.toHaveBeenCalled();
	api.update_progress.mockClear();
	await vi.advanceTimersByTimeAsync(5000);
	expect(api.update_progress).not.toHaveBeenCalled();
});

it('не устанавливает и не начинает ручную подготовку при несохранённых изменениях', async () => {
	const api = desktop();
	const u = createUpdates();
	await u.start();
	const untrack = trackQueue({ unsaved: () => true, flush: async () => false, discard: vi.fn() });
	try {
		await u.install(true);
		expect(u.error).toMatch(/сохранить/);
		await u.prepareManual(true);
		expect(api.prepare_manual_update).not.toHaveBeenCalled();
		expect(api.install_update).not.toHaveBeenCalled();
	} finally {
		untrack();
	}
	setToken('test-session', false, 1);
	await u.install(true);
	expect(api.install_update).toHaveBeenCalledExactlyOnceWith({
		mode: 'local',
		token: 'test-session',
		version: release.version
	});
});

it.each(['local', 'host'] as const)('проверяет право на настройки в режиме %s', async (mode) => {
	const api = desktop({ mode });
	const u = createUpdates();
	await u.start();
	await u.install(false);
	await u.prepareManual(false);
	expect(u.error).toMatch(/правом управления настройками/);
	expect(api.install_update).not.toHaveBeenCalled();
	expect(api.prepare_manual_update).not.toHaveBeenCalled();
});

it('после смены режима требует нового подтверждения для установки и для подготовки копии', async () => {
	const api = desktop();
	const u = createUpdates();
	await u.start();
	api.update_status.mockResolvedValueOnce({ ...api.info, mode: 'host' });
	await u.install(true);
	expect(u.error).toMatch(/Режим работы изменился/);
	await u.prepareManual(true);
	expect(u.error).toMatch(/Режим работы изменился/);
	expect(api.install_update).not.toHaveBeenCalled();
	expect(api.prepare_manual_update).not.toHaveBeenCalled();
});

it('на хосте передаёт подтверждённый режим и не разрешает ручную установку без проверенной копии', async () => {
	const api = desktop({ mode: 'host' });
	const u = createUpdates();
	await u.start();
	setToken('test-session', false, 1);
	api.prepare_manual_update.mockResolvedValueOnce(null);
	expect(await u.prepareManual(true)).toBeUndefined();
	expect(u.error).toMatch(/копи/);
	expect(api.prepare_manual_update).toHaveBeenCalledExactlyOnceWith({
		mode: 'host',
		token: 'test-session'
	});
	await u.install(true);
	expect(api.install_update).toHaveBeenCalledExactlyOnceWith({
		mode: 'host',
		token: 'test-session',
		version: release.version
	});
});

it('клиент обновляет программу без прав на настройки удалённой базы', async () => {
	const api = desktop({ mode: 'client' });
	const u = createUpdates();
	await u.start();
	api.prepare_manual_update.mockResolvedValueOnce(null);
	expect(await u.prepareManual(false)).toBeNull();
	expect(api.prepare_manual_update).toHaveBeenCalledExactlyOnceWith({ mode: 'client', token: '' });
	await u.install(false);
	expect(api.install_update).toHaveBeenCalledExactlyOnceWith({
		mode: 'client',
		token: '',
		version: release.version
	});
});

it('для ручной установки не скачивает, запрашивает проверенную копию через оболочку', async () => {
	const api = desktop({ manual: 'Пакет deb' });
	const u = createUpdates();
	await u.start();
	await u.download();
	expect(api.download_update).not.toHaveBeenCalled();
	expect(await u.prepareManual(true)).toBe('/data/backups/test');
	expect(api.prepare_manual_update).toHaveBeenCalledExactlyOnceWith({ mode: 'local', token: '' });
});

it('после ошибки связи сохраняет возможность ручной проверки, при обновлении показывает заметки один раз', async () => {
	const api = desktop({ installed: release, current: release.version });
	api.check_update.mockRejectedValueOnce('Нет сети').mockResolvedValueOnce(null);
	const u = createUpdates();
	await u.start();
	expect(u.installed).toEqual(release);
	u.dismissInstalled();
	await u.check();
	expect(u.installed).toBeNull();
	expect(u.error).toBeNull();
	expect(u.checked).toBe(true);
	expect(u.release).toBeNull();
});

it('сохранённые в браузере данные не разрешают скачивание другой версии без согласия', async () => {
	const api = desktop();
	const first = createUpdates();
	first.setAutomatic(false);
	await first.start();
	const next = createUpdates();
	await next.start();
	api.check_update.mockResolvedValueOnce({ ...release, version: '0.1.2' });
	await next.download();
	expect(next.release?.version).toBe('0.1.2');
	expect(api.download_update).not.toHaveBeenCalled();
});

it('при переходе по уведомлению ошибка загрузки остаётся видимой. Для локальной установки обязательно подтверждение копии', async () => {
	const api = desktop();
	api.download_update.mockRejectedValueOnce('Ошибка подписи');
	api.prepare_manual_update.mockResolvedValueOnce(null);
	const u = createUpdates();
	await u.start();
	await u.open();
	expect(u.error).toBe('Ошибка подписи');
	expect(await u.prepareManual(true)).toBeUndefined();
	expect(u.error).toMatch(/копи/);
});

it('при прерванной установке показывает однократное сообщение и не повторяет загрузку автоматически', async () => {
	const api = desktop({ interrupted: 'Запущена прежняя версия' });
	const u = createUpdates();
	await u.start();
	expect(u.interrupted).toBe('Запущена прежняя версия');
	expect(api.download_update).not.toHaveBeenCalled();
	u.dismissInterrupted();
	await u.open();
	expect(u.interrupted).toBeNull();
});

it('перепроверяет при непрерывной работе раз в сутки, при открытом диалоге откладывает проверку', async () => {
	vi.useFakeTimers();
	const api = desktop();
	const u = createUpdates();
	let blocked = false;
	const stop = u.watch(() => blocked);
	await vi.advanceTimersByTimeAsync(0);
	expect(api.check_update).toHaveBeenCalledTimes(1);
	blocked = true;
	await vi.advanceTimersByTimeAsync(86400000);
	expect(api.check_update).toHaveBeenCalledTimes(1);
	blocked = false;
	await vi.advanceTimersByTimeAsync(60000);
	expect(api.check_update).toHaveBeenCalledTimes(2);
	stop();
	await vi.advanceTimersByTimeAsync(172800000);
	expect(api.check_update).toHaveBeenCalledTimes(2);
});

it('после неудачной фоновой проверки повторяет через час, после успеха ждёт сутки', async () => {
	vi.useFakeTimers();
	const api = desktop();
	api.check_update.mockRejectedValueOnce('Нет сети').mockResolvedValue(null);
	const updates = createUpdates();
	await updates.start();
	const stop = updates.watch(() => false);
	try {
		await vi.advanceTimersByTimeAsync(0);
		await vi.advanceTimersByTimeAsync(3_599_999);
		expect(api.check_update).toHaveBeenCalledTimes(1);
		await vi.advanceTimersByTimeAsync(1);
		expect(api.check_update).toHaveBeenCalledTimes(2);
		await vi.advanceTimersByTimeAsync(86_399_999);
		expect(api.check_update).toHaveBeenCalledTimes(2);
		await vi.advanceTimersByTimeAsync(1);
		expect(api.check_update).toHaveBeenCalledTimes(3);
	} finally {
		stop();
	}
});
