import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { startJournal } from './archive.js';
import { trace, type Entry } from './journal.js';
afterEach(leaveDesktop);
it('пишет начало, сводку и отказ вместо сохранения каждого опроса', async () => {
	const saved: Entry[] = [];
	mockIPC((cmd, args) => {
		if (cmd === 'support_append') saved.push(...(args as { entries: Entry[] }).entries);
	});
	startJournal();
	for (let i = 0; i < 100; i++)
		trace('api', 'GET /orders · длительность 4 мс', false, undefined, undefined, true);
	trace('api', 'отказ', true);
	await vi.dynamicImportSettled();
	expect(saved.length).toBeLessThan(12);
	expect(saved[0]?.message).toContain('GET');
	expect(saved.some((e) => e.message.includes('×100'))).toBe(true);
	expect(saved.at(-1)?.failed).toBe(true);
});

it('передаёт в архив номер базы, с которой пришёл ответ', async () => {
	const { request } = await import('#lib/api/client.js');
	const database = 'a'.repeat(32);
	const calls: unknown[] = [];
	mockIPC((_cmd, args) => {
		calls.push(args);
	});
	startJournal();
	vi.stubGlobal('fetch', async () =>
		Response.json({}, { headers: { 'x-mw-support-scope': database } })
	);
	await request('GET', '/orders');
	await vi.dynamicImportSettled();
	expect(calls.at(-1)).toMatchObject({ database });
	vi.unstubAllGlobals();
});

it('не переносит историю другой базы после перезагрузки браузера', async () => {
	const { request } = await import('#lib/api/client.js');
	const { resetSupport, supportReport } = await import('./journal.js');
	resetSupport();
	sessionStorage.setItem(
		'mw.support.v2',
		JSON.stringify({
			scope: 'public',
			database: 'a'.repeat(32),
			entries: [
				{
					id: 'id',
					at: Date.now(),
					operation: 'one',
					message: 'Старая база',
					section: 'app',
					failed: true
				}
			]
		})
	);
	startJournal();
	vi.stubGlobal('fetch', async () =>
		Response.json({}, { headers: { 'x-mw-support-scope': 'b'.repeat(32) } })
	);
	await request('GET', '/server-info');
	expect(supportReport().text).not.toContain('Старая база');
	window.dispatchEvent(new Event('pagehide'));
	expect(JSON.parse(sessionStorage.getItem('mw.support.v2')!).database).toBe('b'.repeat(32));
	vi.unstubAllGlobals();
});
