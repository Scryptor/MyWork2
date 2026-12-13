import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { leaveDesktop } from './fake-desktop.js';
import { maintainVps } from './vps-maintenance.js';

afterEach(() => {
	clearToken();
	leaveDesktop();
	vi.useRealTimers();
});

it('проверяет срок при входе и раз в сутки, прекращает проверку при выходе', async () => {
	vi.useFakeTimers();
	const calls: unknown[] = [];
	const notice = vi.fn();
	mockIPC((name, args) => {
		calls.push([name, args]);
		return true;
	});
	setToken('synthetic', false, 1);
	const stop = maintainVps(notice);
	window.dispatchEvent(new Event('online'));
	await vi.dynamicImportSettled();
	expect(calls).toEqual([['vps_maintain', { token: 'synthetic' }]]);
	expect(notice).toHaveBeenCalledOnce();
	await vi.advanceTimersByTimeAsync(86400000);
	await vi.dynamicImportSettled();
	expect(calls).toHaveLength(2);
	expect(notice).toHaveBeenCalledOnce();
	clearToken();
	await vi.advanceTimersByTimeAsync(86400000);
	await vi.dynamicImportSettled();
	expect(calls).toHaveLength(2);
	stop?.();
	setToken('other', false, 2);
	window.dispatchEvent(new Event('online'));
	await vi.advanceTimersByTimeAsync(86400000);
	await vi.dynamicImportSettled();
	expect(calls).toHaveLength(2);
});
