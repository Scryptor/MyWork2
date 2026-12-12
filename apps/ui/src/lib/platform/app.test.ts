import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it } from 'vitest';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { clearToken, setToken } from '#lib/api/session.js';
import { canControlProgram, openFolder, openWorkFolder, restartProgram } from './app.js';

// The program restarts and opens a folder through its own commands; in a browser both say why not.

afterEach(leaveDesktop);
afterEach(clearToken);

function desktop(fail?: { command: string; error: unknown }) {
	const calls: [string, unknown][] = [];
	mockIPC((cmd, args) => {
		calls.push([cmd, args]);
		if (fail && cmd === fail.command) throw fail.error;
		return null;
	});
	return calls;
}

describe('in a browser', () => {
	it('the program cannot be controlled, and a command says why', async () => {
		expect(canControlProgram()).toBe(false);
		await expect(openFolder('/x')).rejects.toThrow(
			'Это работает только в программе для компьютера'
		);
		await expect(restartProgram()).rejects.toThrow(
			'Это работает только в программе для компьютера'
		);
	});
});

describe('in the desktop program', () => {
	it('restarts the program by its command', async () => {
		const calls = desktop();
		expect(canControlProgram()).toBe(true);
		await restartProgram();
		expect(calls.map(([cmd]) => cmd)).toEqual(['restart_app']);
	});

	it('передаёт сеанс для проверки прав на папку резервных копий', async () => {
		const calls = desktop();
		setToken('test-session', false, 1);
		await openFolder('/x');
		expect(calls).toEqual([['open_folder', { path: '/x', token: 'test-session' }]]);
	});

	it('the error of the program (a string) becomes an Error with that text', async () => {
		desktop({ command: 'open_folder', error: 'Папки нет: /x' });
		const failure = openFolder('/x');
		await expect(failure).rejects.toBeInstanceOf(Error);
		await expect(failure).rejects.toThrow('Папки нет: /x');
	});

	it('an error of another shape says the program could not do it', async () => {
		desktop({ command: 'restart_app', error: { code: 7 } });
		await expect(restartProgram()).rejects.toThrow('Программа не смогла выполнить команду');
	});
});

it('передаёт только номер заказа, подпапку и сеанс, браузеру достаётся встроенный список', async () => {
	expect(await openWorkFolder(41, '')).toBe(false);
	const calls: [string, unknown][] = [];
	mockIPC((cmd, args) => {
		calls.push([cmd, args]);
		return true;
	});
	setToken('test-session', false, 1);
	expect(await openWorkFolder(41, '')).toBe(true);
	expect(await openWorkFolder(41, 'Схемы/Платы')).toBe(true);
	expect(calls).toEqual([
		['open_work_folder', { id: 41, subfolder: '', token: 'test-session' }],
		['open_work_folder', { id: 41, subfolder: 'Схемы/Платы', token: 'test-session' }]
	]);
});
