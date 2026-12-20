import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { startJournal } from './archive.js';
import { snapshot, supportReport, trace, type Entry } from './journal.js';
afterEach(leaveDesktop);

it('при смене базы оставляет события в окне и отличает это от отказа хранилища', async () => {
	resetSession();
	let problem = 'profile_unavailable';
	mockIPC(() => {
		throw problem;
	});
	startJournal();
	trace('vps', 'Переключение мастерской');
	await vi.dynamicImportSettled();
	const first = supportReport().text;
	expect(first).toContain('Переключение мастерской');
	expect(first).toContain('только в этом окне');
	expect(first).not.toContain('Хранилище журнала');
	problem = 'Ошибка записи';
	trace('vps', 'Запись после перехода');
	await vi.dynamicImportSettled();
	const both = supportReport().text;
	expect(both).toContain('только в этом окне');
	expect(both).toContain('Хранилище журнала');
	resetSession();
	expect(snapshot().notices).toEqual([]);
	trace('app', 'Новый сеанс');
	await vi.dynamicImportSettled();
	expect(supportReport().text).toContain('Хранилище журнала');
	expect(supportReport().text).not.toMatch(/Переключение мастерской|только в этом окне/);
	resetSession();
});

it('не переносит поздний отказ архива в новый сеанс', async () => {
	const late = Promise.withResolvers<void>();
	mockIPC(() => late.promise);
	startJournal();
	trace('vps', 'Переключение мастерской');
	await vi.dynamicImportSettled();
	resetSession();
	late.reject('profile_unavailable');
	await vi.dynamicImportSettled();
	expect(snapshot().notices).toEqual([]);
});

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

it('читает журнал прежней версии без подмен в памяти и на диске', async () => {
	const { beginSupportRequest } = await import('./journal.js');
	resetSession();
	const message =
		'HTTP 409 · /intake-drafts/fixture_key/attachments · attachments/drafts/fixture_key/1.jpg · C:\\attachments\\drafts\\fixture_key\\2.jpg';
	sessionStorage.setItem(
		'mw.support.v2',
		JSON.stringify({
			scope: 'public',
			entries: [
				{ id: 'one', operation: 'request', section: 'api', failed: true, at: Date.now(), message }
			]
		})
	);
	startJournal();
	beginSupportRequest()();
	const { text } = supportReport();
	expect(text).toContain(message);
	expect(JSON.parse(sessionStorage.getItem('mw.support.v2')!).entries[0].message).toBe(message);
	resetSession();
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

it('запись до первого ответа сервера не стирает восстановленную историю', () => {
	resetSession();
	const key = 'mw.support.v2';
	const old = {
		id: 'one',
		operation: 'request',
		section: 'api',
		failed: true,
		at: Date.now(),
		message: 'Старое событие'
	};
	sessionStorage.setItem(
		key,
		JSON.stringify({ scope: 'public', database: 'a'.repeat(32), entries: [old] })
	);
	startJournal();
	trace('app', 'Свежее событие');
	window.dispatchEvent(new Event('pagehide'));
	expect(supportReport().text).not.toContain('Старое событие');
	expect(JSON.parse(sessionStorage.getItem(key)!)).toMatchObject({
		entries: [old, { message: 'Свежее событие' }],
		incomplete: false
	});
	resetSession();
});
