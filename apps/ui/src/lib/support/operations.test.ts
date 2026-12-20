import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it, vi } from 'vitest';
import { request, requestPreview, upload } from '#lib/api/client.js';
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

it('сохраняет ошибку запроса, статус и время с адресом и ответом, без заголовков и тела', async () => {
	setToken('secret-token', false, 1);
	vi.stubGlobal('fetch', async () =>
		Response.json({ code: 'secret-code', message: 'secret-message' }, { status: 409 })
	);
	await expect(
		request('POST', '/orders/secret-order', {
			query: { ticket: 'order-37' },
			body: { pin: '000752' }
		})
	).rejects.toMatchObject({ status: 409 });
	const { text } = supportReport();
	expect(text).toMatch(/HTTP 409.+\d+ мс/);
	expect(text).toContain('ticket=order-37');
	expect(text).not.toMatch(/secret-token|000752|Bearer/);
});

it('сохраняет исходный ключ черновика, маршрут, код и номер запроса', async () => {
	const { listDraftAttachments, discardDraft } = await import('#lib/api/attachments.js');
	const key = 'draft-a1234567b'.repeat(2);
	const id = 'a4'.repeat(16);
	const urls: string[] = [];
	vi.stubGlobal('fetch', async (url: string) => {
		urls.push(String(url));
		return Response.json({ code: 'missing' }, { status: 404, headers: { 'X-MW-Request-Id': id } });
	});
	await expect(listDraftAttachments(key)).rejects.toMatchObject({ status: 404 });
	await expect(discardDraft(key)).rejects.toMatchObject({ status: 404 });
	const { selected, text } = supportReport();
	expect(urls[0]).toContain('/intake-drafts/' + key + '/attachments');
	expect(text).toContain(key);
	expect(text).toContain('HTTP 404');
	expect(text).toContain(id);
	expect(selected[0]?.message).toContain('/intake-drafts/' + key + '/attachments');
	expect(selected[1]?.message).toContain('/intake-drafts/' + key + ' ·');
});

it('в разделе телефона показывает сбой отправки снимка, отменённый запрос пропускает', async () => {
	vi.stubGlobal(
		'fetch',
		vi
			.fn()
			.mockRejectedValueOnce(new TypeError('token=неизвестная лексема'))
			.mockRejectedValueOnce(new DOMException('secret', 'AbortError'))
	);
	await expect(
		upload('/mobile/photos', new Blob(['secret']), undefined, 'POST', 'secret')
	).rejects.toMatchObject({ status: 0 });
	await expect(request('POST', '/mobile/status')).rejects.toMatchObject({ name: 'AbortError' });
	const { text } = supportReport('phone');
	expect(text).toContain('Отправка снимка');
	expect(text).toContain('Нет ответа');
	expect(text).toContain('token=неизвестная лексема');
	expect(text).not.toMatch(/secret|статуса/);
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

it('показывает ответ при выдаче приглашения, учитывает опрос и пропускает отзыв прежнего сеанса', async () => {
	setToken('one', true, 1);
	vi.stubGlobal('fetch', async () => Response.json({ code: 'secret-code', pin: '000752' }));
	await request('POST', '/mobile/tickets', { token: 'one' });
	await request('POST', '/mobile/status', { token: 'one' });
	const { text } = supportReport('phone');
	expect(text).toContain('Запрос приглашения · HTTP 200');
	expect(text).not.toContain('secret');
	expect(text).not.toMatch(/000752/);
	resetSession();
	setToken('two', true, 2);
	await request('POST', '/mobile/revoke', { token: 'one' });
	expect(supportReport().text).toContain('Нет событий');
});

it('показывает отказ проверки сетевых портов с текстом причины', async () => {
	mockIPC(() => {
		throw 'ECONNREFUSED';
	});
	await expect(desktopCommand('check_network_ports')).rejects.toThrow('ECONNREFUSED');
	expect(supportReport().text).toContain('Не удалось проверить сетевые порты');
	expect(supportReport().text).toContain('ECONNREFUSED');
});

it('отмечает сбой команды рабочего места без PIN, пропускает поздний ответ', async () => {
	mockIPC(() => {
		throw new Error('secret/path');
	});
	await expect(
		desktopCommand('use_workshop', { pin: '000752', address: '192.0.2.15' })
	).rejects.toThrow('secret/path');
	const { text } = supportReport('network');
	expect(text).toMatch(/Не удалось подключиться[\s\S]+\d+ мс/);
	expect(text).toContain('secret/path');
	expect(text).not.toMatch(/000752/);
	const pending = desktopCommand('vps_install');
	resetSession();
	await expect(pending).rejects.toThrow('secret/path');
	expect(supportReport().text).toContain('Нет событий');
});

it('связывает запрос и конфликт, сохраняет сообщение и исключает тело', async () => {
	let id = '';
	vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
		id = new Headers(init.headers).get('X-MW-Request-Id') ?? '';
		return Response.json(
			{
				code: 'conflict',
				message: '192.0.2.15:8443 token=ошибка разбора · поле 3',
				current_version: 19,
				fields: [{ field: 'name', message: 'Требуется имя' }]
			},
			{ status: 409 }
		);
	});
	await expect(
		request('PATCH', '/orders/15', {
			body: { version: 18, password: 'hidden' },
			query: { ticket: 'order-15' }
		})
	).rejects.toMatchObject({ status: 409 });
	expect(id).toMatch(/^[a-f0-9]{32}$/);
	const { text } = supportReport();
	for (const part of [
		id,
		'192.0.2.15:8443 token=ошибка разбора · поле 3',
		'ticket=order-15',
		'/orders/15',
		'conflict',
		'Требуется имя',
		'18',
		'19'
	])
		expect(text).toContain(part);
	expect(text).not.toContain('hidden');
});

it('различает сетевой отказ и повреждённый ответ, объединяет опросы', async () => {
	vi.stubGlobal(
		'fetch',
		vi
			.fn()
			.mockResolvedValueOnce(new Response('{bad'))
			.mockImplementation(async () => Response.json({}))
	);
	await expect(request('GET', '/orders/17')).rejects.toThrow('Не удалось выполнить запрос');
	for (let i = 0; i < 5; i++) await request('GET', '/orders/18');
	const { text } = supportReport('all', 'session');
	expect(text).toContain('разбор JSON');
	expect(text).toContain('×5');
});

it('не обрезает строки исключения рабочего места и сохраняет стек', async () => {
	const cause = 'https://staff@192.0.2.15:8443/path#info\nCookie: неверный параметр · 123-456';
	mockIPC(() => {
		throw new Error(cause);
	});
	await expect(desktopCommand('inspect_workshop', { address: 'MW1.example' })).rejects.toThrow();
	const { text } = supportReport();
	expect(text).toContain(cause);
	expect(text).toContain('MW1.example');
});

it('показывает результат записи и размер выборки без копирования тел ответа', async () => {
	vi.stubGlobal(
		'fetch',
		vi
			.fn()
			.mockResolvedValueOnce(Response.json({ id: 71, version: 19, name: 'не часть журнала' }))
			.mockResolvedValueOnce(Response.json({ items: [{ id: 71 }, { id: 72 }], total: 15 }))
	);
	await request('PATCH', '/orders/71', { body: { version: 18 } });
	await request('GET', '/orders');
	const { text } = supportReport();
	expect(text).toContain('Отправлена версия 18');
	expect(text).toContain('Результат · id=71 · version=19');
	expect(text).toContain('items=2 · total=15');
	expect(text).not.toContain('не часть журнала');
});

it('связывает пробу, отдельные попытки публикации и причины отказа', async () => {
	const ids: string[] = [];
	mockIPC((cmd, args) => {
		ids.push((args as { supportId: string }).supportId);
		if (cmd === 'vps_probe') return { operation_id: 'transfer' };
		if (ids.length === 2) throw new Error('timeout');
		return { operation_id: 'transfer', problem: 'https_failed' };
	});
	await desktopCommand('vps_probe');
	await expect(desktopCommand('vps_https', { operationId: 'transfer' })).rejects.toThrow();
	await desktopCommand('vps_https', { operationId: 'transfer' });
	expect(new Set(ids).size).toBe(3);
	const { selected } = supportReport();
	expect(selected.map((e) => e.operation)).toEqual(['transfer', ids[1], ids[2], ids[2]]);
	expect(selected[0]?.message).toContain(ids[0]!);
});

it('видит прерванное обновление и текст ошибки без сообщения в стеке WebKit', async () => {
	mockIPC((cmd) => {
		if (cmd === 'update_status') return { interrupted: 'Обновление сорвано' };
		const error = new Error('Нет доступа');
		error.stack = 'app@file.js:15';
		throw error;
	});
	await desktopCommand('update_status');
	await expect(desktopCommand('print_pdf')).rejects.toThrow();
	const { text } = supportReport();
	for (const part of ['Обновление сорвано', 'Нет доступа', 'app@file.js:15'])
		expect(text).toContain(part);
});

it('смена базы отсекает старый журнал и поздний ответ, сохраняет работу без сети и со старым сервером', async () => {
	const database = (digit: string) =>
		Response.json({}, { headers: { 'X-MW-Support-Scope': digit.repeat(32) } });
	const late = Promise.withResolvers<Response>();
	vi.stubGlobal(
		'fetch',
		vi
			.fn()
			.mockResolvedValueOnce(database('a'))
			.mockReturnValueOnce(late.promise)
			.mockResolvedValueOnce(database('b'))
			.mockRejectedValueOnce(new Error('offline'))
			.mockResolvedValueOnce(Response.json({}))
	);
	await request('GET', '/old');
	const pending = request('GET', '/late');
	await request('GET', '/current');
	late.resolve(database('a'));
	await pending;
	await expect(request('GET', '/offline')).rejects.toMatchObject({ status: 0 });
	await request('GET', '/legacy');
	const { text } = supportReport();
	expect(text).not.toMatch(/\/old|\/late/);
	for (const path of ['/current', '/offline', '/legacy']) expect(text).toContain(path);
});

it('сохраняет все параметры поиска в исходном виде URL', async () => {
	const query = {
		q: 'https://staff@shop.example/pair#screen',
		ticket: '123-456',
		name: 'MW1.example',
		version: '7'
	};
	vi.stubGlobal('fetch', async () => Response.json({}));
	await request('GET', '/orders', { query });
	expect(supportReport().text).toContain('/orders?' + new URLSearchParams(query).toString());
});

it('отличает сбой импорта от запасного шаблона документа', async () => {
	vi.stubGlobal('fetch', async () => Response.json({}, { headers: { 'x-mw-support-error': '1' } }));
	await request('GET', '/legacy-import/current');
	const { text } = supportReport();
	expect(text).toContain('Ошибка импорта');
	expect(text).not.toContain('запасной');
});

it('связывает замену портов с попыткой и сохраняет запрошенные и предложенные значения', async () => {
	const { beginSupport } = await import('./journal.js');
	let id = '';
	mockIPC((_cmd, args) => {
		id = (args as { supportId: string }).supportId;
		return { host: 8444, phone: 9444 };
	});
	const record = beginSupport();
	const ports = await desktopCommand('check_network_ports', {
		request: { host: 8443, phone: { ip: '192.0.2.15', port: 9443 } }
	});
	record('portsSuggested', undefined, ports);
	const { text, selected } = supportReport('network', 'failure');
	expect(selected.map((e) => e.operation)).toEqual([id, id]);
	for (const item of [
		'host=8443',
		'host=8444',
		'9443',
		'phone=9444',
		'192.0.2.15',
		'предложена замена'
	])
		expect(text).toContain(item);
});

it('в ответе команды различает отказ проверки HTTPS, проверенный SSH и успешный опрос', async () => {
	const status = {
		stage: 'ready',
		operation_id: 'a'.repeat(32),
		support_id: '',
		route: 'ssh',
		ssh_checked: true,
		published: false,
		https: { status: 'pending', local: 'ok' },
		workstation: 'failed',
		issue: { source: 'workstation', stage: 'tcp', code: 'timeout', resource: '192.0.2.7:8443' },
		problem: 'publish_failed',
		invitation: 'MW1.hidden'
	};
	mockIPC((cmd, args) => {
		if (cmd === 'vps_https') status.support_id = (args as { supportId: string }).supportId;
		return status;
	});
	await expect(
		desktopCommand('vps_https', { token: 'hidden', action: { kind: 'diagnose' } })
	).resolves.toEqual(status);
	await desktopCommand('vps_status');
	const { text, selected } = supportReport(
		'vps',
		'failure',
		undefined,
		undefined,
		undefined,
		undefined,
		{
			operation: status.support_id,
			cause: status.issue
		}
	);
	expect(text).toContain('pending');
	expect(text).toContain('failed');
	expect(text).toContain('ssh');
	expect(text).toContain('tcp/timeout');
	expect(text).not.toMatch(/выполнено|hidden|vps_status/);
	expect(selected.at(-1)?.failed).toBe(true);
	expect(supportReport().selected.at(-1)?.failed).toBe(false);
});

it('показывает локальный отказ сервера без выдуманной проверки с рабочего места', async () => {
	mockIPC((_cmd, args) => ({
		support_id: (args as { supportId: string }).supportId,
		problem: null,
		route: 'ssh',
		workstation: 'unchecked',
		https: { status: 'confirmed', local: 'failed' }
	}));
	await desktopCommand('vps_https');
	const { selected, text } = supportReport('vps', 'failure');
	expect(selected.at(-1)?.failed).toBe(true);
	expect(text).toContain('local=failed');
	expect(text).toContain('workstation=unchecked');
	expect(text).not.toMatch(/выполнено|tcp\/timeout/);
});

it('удаление реквизитов получает свой номер, не приписывает предыдущей попытке старый отказ', async () => {
	const previous = 'a'.repeat(32);
	let request: string | undefined;
	mockIPC((_cmd, args) => {
		request = (args as { supportId?: string }).supportId;
		return { support_id: previous, problem: 'publish_failed', remembered: false };
	});
	await desktopCommand('vps_forget', { operationId: 'transfer' });
	const { selected, text } = supportReport();
	expect(selected.at(-1)?.operation).not.toBe(previous);
	expect(request).toMatch(/^[a-f0-9]{32}$/);
	expect(selected.at(-1)?.operation).toBe(request);
	expect(selected.at(-1)?.failed).toBe(false);
	expect(text).not.toContain('publish_failed');
	mockIPC(() => Promise.reject('store_locked'));
	await expect(desktopCommand('vps_forget', { operationId: 'transfer' })).rejects.toThrow();
	const failure = supportReport().selected.at(-1);
	expect(failure?.operation).not.toBe(request);
	expect(failure?.failed).toBe(true);
});

it('открытие SSH не выдаёт старый отказ публикации за новый', async () => {
	mockIPC(() => ({
		support_id: 'a'.repeat(32),
		problem: 'publish_failed',
		workstation: 'failed',
		route: 'ssh',
		published: false,
		https: { status: 'pending', local: 'ok' }
	}));
	await desktopCommand('vps_https', { action: { kind: 'open_ssh', review_id: 'hidden' } });
	const { selected, text } = supportReport();
	expect(selected.some((e) => e.failed)).toBe(false);
	expect(text).not.toMatch(/publish_failed|hidden/);
});

it('успешный опрос состояния не подменяет утраченную попытку свежей записью или повторной проблемой', async () => {
	const operation = '1'.repeat(32);
	mockIPC(() => ({
		support_id: operation,
		operation_id: operation,
		problem: 'publish_failed',
		stage: 'ready'
	}));
	await desktopCommand('vps_status');
	await desktopCommand('vps_status');
	const report = supportReport('vps', 'failure', undefined, undefined, undefined, undefined, {
		operation
	});
	expect(report.text).toContain('История этой попытки недоступна');
	expect(supportReport().selected.filter((e) => e.failed)).toHaveLength(0);
});

it('записывает результат чтения файла без содержимого и отдельного билета доступа', async () => {
	const fetch = vi
		.fn()
		.mockResolvedValue(new Response('ABCXYZ', { headers: { 'Content-Type': 'image/png' } }));
	vi.stubGlobal('fetch', fetch);
	await requestPreview(
		'/orders/22/files',
		'synthetic-preview-grant',
		new AbortController().signal,
		100
	);
	expect(fetch.mock.calls[0]![0]).toContain('ticket=synthetic-preview-grant');
	const { text } = supportReport();
	expect(text).toContain('/orders/22/files');
	expect(text).toContain('image/png · 6 байт');
	expect(text).not.toMatch(/ABCXYZ|synthetic-preview-grant/);
});

it('при недоступном SSH оставляет выбор публикации, адрес, сеть и порт до ответа сервера', async () => {
	mockIPC(() => {
		throw new Error('channel closed · ticket: код 123-456');
	});
	await expect(
		desktopCommand('vps_https', {
			operationId: 'a'.repeat(32),
			token: 'not-input-data',
			action: {
				kind: 'publish',
				endpoint: { ip: '192.0.2.17', bind: '0.0.0.0', source: '192.0.2.0/24', https_port: 8443 }
			}
		})
	).rejects.toThrow('channel closed');
	const { text } = supportReport();
	for (const part of [
		'kind=publish',
		'ip=192.0.2.17',
		'bind=0.0.0.0',
		'source=192.0.2.0/24',
		'https_port=8443',
		'ticket: код 123-456',
		'a'.repeat(32)
	])
		expect(text).toContain(part);
	expect(text).not.toContain('not-input-data');
});

it('сохраняет исходный код и факты проверки рабочего места, даже если это развёрнутое сообщение', async () => {
	const reason = 'TLS-18443 · timeout, token=заказ 123-456';
	const fingerprint = 'cd'.repeat(32);
	mockIPC((_cmd, args) => ({
		support_id: (args as { supportId: string }).supportId,
		problem: reason,
		workstation: 'failed',
		route: 'ssh',
		ssh_checked: true,
		https: { status: 'pending', local: 'ok', ca_sha256: fingerprint },
		issue: {
			stage: 'tcp',
			code: 'timeout',
			source: 'workstation',
			resource: '192.0.2.8:18443',
			expected: 'соединение',
			actual: '12000 мс'
		}
	}));
	await desktopCommand('vps_https', { action: { kind: 'diagnose' } });
	const { text } = supportReport();
	for (const part of [
		reason,
		'kind=diagnose',
		'ssh_checked=true',
		'192.0.2.8:18443',
		'соединение',
		'12000 мс',
		fingerprint
	])
		expect(text).toContain(part);
});

it('в обычной работе записывает результат печати, переноса и обновления, не копирует файл', async () => {
	mockIPC((name) => {
		if (name === 'printer_dpi') return 203;
		if (name === 'list_printers') return [{ name: 'Этикетки 123-456', is_default: true }];
		if (name === 'prepare_transfer')
			return [
				'/tmp/Заказы 123-456',
				{ orders: 4, clients: 3, files: 2, attachments: 2, rows: 79, bytes: 19765 }
			];
		if (name === 'update_progress') return { received: 1024, total: 4096 };
		if (name === 'open_work_folder') return false;
	});
	await desktopCommand('list_printers');
	await desktopCommand('printer_dpi', { printer: 'Этикетки 123-456' });
	await desktopCommand('print_pages', {
		copies: 2,
		pagesBase64: ['test-page', 'second-page'],
		widthMm: 45,
		heightMm: 30
	});
	await desktopCommand('prepare_transfer', { parent: '/tmp' });
	await desktopCommand('update_progress');
	await desktopCommand('open_work_folder', { id: 72, subfolder: 'операции' });
	const { text } = supportReport();
	for (const fact of [
		'Этикетки 123-456',
		'203',
		'copies=2',
		'widthMm=45',
		'Страниц 2',
		'/tmp/Заказы 123-456',
		'orders=4',
		'bytes=19765',
		'received=1024',
		'total=4096',
		'id=72',
		'Результат · false'
	])
		expect(text).toContain(fact);
	expect(text).not.toContain('test-page');
});

it('показывает выбранный при установке адрес HTTPS и явное отключение сетевых слушателей', async () => {
	mockIPC(() => undefined);
	await desktopCommand('vps_install', {
		approval: {
			install_docker: true,
			https: { ip: '192.0.2.9', bind: '0.0.0.0', source: '192.0.2.0/24', https_port: 28443 }
		}
	});
	await desktopCommand('vps_install', { approval: { install_docker: false, https: null } });
	await desktopCommand('set_lan_http', { config: null });
	await desktopCommand('set_host', { port: null });
	const messages = supportReport().selected.map((e) => e.message);
	expect(messages[0]).toMatch(/install_docker=true.*ip=192\.0\.2\.9.*https_port=28443/);
	expect(messages[1]).toContain('https=null');
	expect(messages[2]).toContain('config=null');
	expect(messages[3]).toContain('port=null');
});

it('сохраняет в локальном журнале текст, место и подсказки диагностики Typst', async () => {
	const diagnostics = [
		{
			place: { block: [5, 1, 2], line: 47, column: 9 },
			message: 'unknown variable: token_123456',
			hints: ['did you mean total?']
		},
		{ place: null, message: 'Ошибка без привязки к блоку', hints: [] }
	];
	vi.stubGlobal(
		'fetch',
		vi
			.fn()
			.mockResolvedValue(
				Response.json(
					{ code: 'validation', message: 'Ошибка в своём Typst-коде', fields: [], diagnostics },
					{ status: 422 }
				)
			)
	);
	await expect(request('POST', '/preview')).rejects.toMatchObject({ status: 422 });
	const { text } = supportReport();
	for (const part of [
		'unknown variable: token_123456',
		'5.1.2',
		'строка 47',
		'столбец 9',
		'did you mean total?',
		'Ошибка без привязки к блоку'
	])
		expect(text).toContain(part);
});

it('при успешном осмотре со старой причиной VPS отличает её от новой ошибки с рабочего места', async () => {
	const old = {
		source: 'server',
		resource: '8443',
		code: 'occupied',
		stage: 'port',
		checked_at: 12
	};
	const status = {
		workstation: 'unchecked',
		problem: 'publish_failed',
		ssh_checked: true,
		issue: old,
		https: { revision: '01', status: 'off', local: 'unchecked', issue: old, rollback: 'ok' }
	};
	mockIPC((_cmd, args) => ({ ...status, support_id: (args as { supportId: string }).supportId }));
	await desktopCommand('vps_https', { action: { kind: 'diagnose' } });
	const archived = supportReport().selected.at(-1)!;
	expect(archived.failed).toBe(false);
	expect(archived.message).toContain('Сохранённая причина');
	expect(archived.message).toContain('occupied');
	status.workstation = 'failed';
	status.issue = {
		source: 'workstation',
		resource: '192.0.2.15:18443',
		code: 'timeout',
		stage: 'tcp',
		checked_at: 15
	};
	await desktopCommand('vps_https', { action: { kind: 'diagnose' } });
	expect(supportReport().selected.at(-1)?.failed).toBe(true);
});
