import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { getMenuPreferences, putMenuPreferences } from '#lib/api/context-menus.js';
import { createPreferences } from './preferences.svelte.js';
import { useMenuLocks } from './locks.test-helper.js';
import type { MenuProfile } from './model.js';
vi.mock('#lib/api/context-menus.js', () => ({
	getMenuPreferences: vi.fn(),
	putMenuPreferences: vi.fn()
}));
const a: MenuProfile = { version: 1, sections: { orders: [] } };
const empty = { version: 0, document: '' };
useMenuLocks();
beforeEach(() => {
	vi.resetAllMocks();
	localStorage.clear();
});
afterEach(() => {
	localStorage.clear();
	vi.unstubAllGlobals();
});
it('без входа работает локально, личные настройки не смешиваются с общими', async () => {
	const p = createPreferences();
	await p.load(null);
	await p.save(a);
	expect(putMenuPreferences).not.toHaveBeenCalled();
	vi.mocked(getMenuPreferences).mockResolvedValue(empty);
	await p.load(2);
	expect(p.profile.sections.orders).toBeUndefined();
	await p.load(null);
	expect(p.profile).toEqual(a);
});
it('отложенный ответ предыдущей сессии не подменяет профиль', async () => {
	const p = createPreferences();
	const later = Promise.withResolvers<typeof empty>();
	vi.mocked(getMenuPreferences).mockReturnValueOnce(later.promise).mockResolvedValueOnce(empty);
	const first = p.load(1);
	await p.load(2);
	later.resolve({ version: 1, document: JSON.stringify(a) });
	await first;
	expect(p.profile.sections.orders).toBeUndefined();
});

it.each([null, 4])(
	'две вкладки сохраняют локальные меню с проверкой исходной редакции, сотрудник %s',
	async (id) => {
		vi.mocked(getMenuPreferences).mockRejectedValue(new ApiError(404, 'not_found', '', null));
		const first = createPreferences();
		const second = createPreferences();
		await first.load(id);
		await second.load(id);
		const original = second.profile;
		const other: MenuProfile = { version: 1, sections: { clients: [] } };
		await first.save(a);
		await expect(second.save(other)).rejects.toThrow('другой вкладке');
		expect(second.profile).toBe(original);
		expect(localStorage.getItem('mw.contextMenus.v1.' + (id ?? 'local'))).toBe(JSON.stringify(a));
		await second.save(a);
		expect(second.profile).toEqual(a);
		await second.save(other);
		await first.load(id);
		expect(first.profile).toEqual(other);
		expect(putMenuPreferences).not.toHaveBeenCalled();
	}
);

it.each(['запись в другой вкладке', 'смена сеанса'])(
	'проверяет хранилище и сеанс после ожидания Web Locks — %s',
	async (change) => {
		const ready = Promise.withResolvers<void>();
		const request = vi.fn(async (_key: string, write: () => void) => {
			await ready.promise;
			write();
		});
		vi.stubGlobal('navigator', { locks: { request } });
		const p = createPreferences();
		const key = 'mw.contextMenus.v1.local';
		await p.load(null);
		const saving = p.save(a);
		expect(request).toHaveBeenCalledExactlyOnceWith(key, expect.any(Function));
		if (change === 'смена сеанса') {
			vi.mocked(getMenuPreferences).mockRejectedValue(new ApiError(404, 'not_found', '', null));
			await p.load(2);
			ready.resolve();
			await saving;
			expect(localStorage.length).toBe(0);
		} else {
			localStorage.setItem(key, '{"version":2}');
			ready.resolve();
			await expect(saving).rejects.toThrow('другой вкладке');
			expect(localStorage.getItem(key)).toBe('{"version":2}');
		}
		expect(p.profile.sections.orders).toBeUndefined();
	}
);
it('без обоих механизмов блокировки сохраняет прежний профиль на диске', async () => {
	const p = createPreferences();
	await p.load(null);
	await p.save(a);
	vi.stubGlobal('navigator', {});
	vi.stubGlobal('indexedDB', undefined);
	await expect(p.save({ version: 1, sections: {} })).rejects.toThrow('Экспортируйте черновик');
	expect(localStorage.getItem('mw.contextMenus.v1.local')).toBe(JSON.stringify(a));
	expect(p.profile).toEqual(a);
});

it('отказ 409 оставляет исходную версию и данные без подмены локальным вариантом', async () => {
	const p = createPreferences();
	vi.mocked(getMenuPreferences).mockResolvedValue({ ...empty, version: 3 });
	vi.mocked(putMenuPreferences).mockRejectedValue(
		new ApiError(409, 'conflict', 'Обновите меню', null)
	);
	await p.load(4);
	await expect(p.save(a)).rejects.toThrow();
	expect(putMenuPreferences).toHaveBeenCalledWith({ version: 3, document: JSON.stringify(a) });
	expect(p.profile.sections.orders).toBeUndefined();
	expect(localStorage.length).toBe(0);
});

it('после ошибки связи неизвестную версию нельзя перезаписать даже при восстановлении', async () => {
	const p = createPreferences();
	vi.mocked(getMenuPreferences).mockRejectedValue(new ApiError(0, 'network', 'Нет сети', null));
	await p.load(5);
	expect(p.error).not.toBe('');
	expect(p.unreadable).toBe(false);
	await expect(p.save(a, true)).rejects.toThrow();
	expect(putMenuPreferences).not.toHaveBeenCalled();
});
it('нечитаемый профиль на этом компьютере можно заменить только явно', async () => {
	const p = createPreferences();
	const key = 'mw.contextMenus.v1.local';
	localStorage.setItem(key, '{"version":2}');
	await p.load(null);
	expect(p.unreadable).toBe(true);
	await expect(p.save(a)).rejects.toThrow();
	expect(localStorage.getItem(key)).toBe('{"version":2}');
	await p.save(a, true);
	await p.load(null);
	expect(p.profile).toEqual(a);
	expect(p.unreadable).toBe(false);
});
