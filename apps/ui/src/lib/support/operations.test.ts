import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { request, upload } from '#lib/api/client.js';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { desktopCommand } from '#lib/platform/app.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { supportReport } from './journal.js';

afterEach(() => {
	vi.unstubAllGlobals();
	leaveDesktop();
	clearToken();
	resetSession();
});

it('сохраняет ошибку запроса, статус и время без адреса, заголовков, пути, тела и ответа', async () => {
	setToken('secret-token', false, 1);
	vi.stubGlobal('fetch', async () =>
		Response.json({ code: 'secret-code', message: 'secret-message' }, { status: 409 })
	);
	await expect(
		request('POST', '/orders/secret-order', {
			query: { ticket: 'secret-ticket' },
			body: { pin: '000752' }
		})
	).rejects.toMatchObject({ status: 409 });
	const { text } = supportReport();
	expect(text).toMatch(/HTTP 409.+\d+ мс/);
	expect(text).not.toMatch(/secret|orders|000752|Bearer/);
});

it('в разделе телефона показывает сбой отправки снимка, отменённый запрос пропускает', async () => {
	vi.stubGlobal(
		'fetch',
		vi
			.fn()
			.mockRejectedValueOnce(new TypeError('secret'))
			.mockRejectedValueOnce(new DOMException('secret', 'AbortError'))
	);
	await expect(
		upload('/mobile/photos', new Blob(['secret']), undefined, 'POST', 'secret')
	).rejects.toMatchObject({ status: 0 });
	await expect(request('POST', '/mobile/status')).rejects.toMatchObject({ name: 'AbortError' });
	const { text } = supportReport('phone');
	expect(text).toContain('Отправка снимка');
	expect(text).toContain('Нет ответа');
	expect(text).not.toMatch(/secret|статуса|mobile/);
});

it('игнорирует ошибку запроса со старым токеном даже до сброса окна', async () => {
	setToken('one', true, 1);
	vi.stubGlobal('fetch', async () => new Response(null, { status: 500 }));
	const pending = request('GET', '/orders/1');
	clearToken();
	setToken('two', true, 2);
	await expect(pending).rejects.toMatchObject({ status: 500 });
	expect(supportReport().text).toContain('Нет событий');
});

it('показывает ответ при выдаче приглашения, пропускает обычный опрос и отзыв прежнего сеанса', async () => {
	setToken('one', true, 1);
	vi.stubGlobal('fetch', async () => Response.json({ code: 'secret-code', pin: '000752' }));
	await request('POST', '/mobile/tickets', { token: 'one' });
	await request('POST', '/mobile/status', { token: 'one' });
	const { text } = supportReport('phone');
	expect(text).toContain('Запрос приглашения · HTTP 200');
	expect(text).not.toMatch(/secret|000752|статуса/);
	resetSession();
	setToken('two', true, 2);
	await request('POST', '/mobile/revoke', { token: 'one' });
	expect(supportReport().text).toContain('Нет событий');
});

it('показывает отказ проверки сетевых портов без адресов и текста ошибки', async () => {
	mockIPC(() => {
		throw 'secret';
	});
	await expect(desktopCommand('check_network_ports')).rejects.toThrow('secret');
	expect(supportReport().text).toContain('Не удалось проверить сетевые порты');
	expect(supportReport().text).not.toContain('secret');
});

it('отмечает сбой команды рабочего места без аргументов и текста ошибки, пропускает поздний ответ', async () => {
	mockIPC(() => {
		throw new Error('secret/path');
	});
	await expect(
		desktopCommand('use_workshop', { pin: '000752', address: 'secret' })
	).rejects.toThrow('secret/path');
	const { text } = supportReport('network');
	expect(text).toMatch(/Не удалось подключиться.+\d+ мс/);
	expect(text).not.toMatch(/secret|000752/);
	const pending = desktopCommand('vps_install');
	resetSession();
	await expect(pending).rejects.toThrow('secret/path');
	expect(supportReport().text).toContain('Нет событий');
});
