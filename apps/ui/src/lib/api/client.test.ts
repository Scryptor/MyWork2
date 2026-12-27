import { afterEach, describe, expect, it, vi } from 'vitest';
import { ru } from '#lib/i18n/ru.js';
import { uncertainWrite } from '#lib/orders/write-context.js';
import { operationOf } from '#lib/support/journal.js';
import {
	ApiError,
	apiUrl,
	errorMessage,
	errorReason,
	fileNameOf,
	request,
	requestFile,
	requestPreview,
	upload,
	setUnauthenticatedHandler
} from './client.js';
import { logout, revokeToken } from './auth.js';
import { clearToken, getToken, setSessionLostHandler, setToken } from './session.js';

function stubFetch(status: number, body: unknown) {
	const fn = vi.fn(
		async () => new Response(body === undefined ? null : JSON.stringify(body), { status })
	);
	vi.stubGlobal('fetch', fn);
	return fn;
}

afterEach(() => {
	vi.unstubAllGlobals();
	clearToken();
	localStorage.clear();
	setUnauthenticatedHandler(() => {});
	setSessionLostHandler(() => {});
});

describe('a request with an explicit token', () => {
	it('публичное подключение камеры не берёт токен сотрудника из хранилища', async () => {
		const fn = stubFetch(401, { code: 'unauthenticated' });
		const lost = vi.fn();
		setSessionLostHandler(lost);
		setUnauthenticatedHandler(lost);
		setToken('employee', true, 7);
		localStorage.setItem('mw.session', JSON.stringify({ token: 'other', user_id: 8 }));
		await expect(request('POST', '/mobile/camera', { token: null })).rejects.toMatchObject({
			status: 401
		});
		expect(fn).toHaveBeenCalledOnce();
		const init = (fn.mock.calls as unknown as [string, RequestInit][])[0]![1];
		expect(new Headers(init.headers).has('Authorization')).toBe(false);
		expect(lost).not.toHaveBeenCalled();
		expect(getToken()).toBe('employee');
	});

	it('goes with that token, keepalive, and does not follow the storage', async () => {
		const fn = stubFetch(204, undefined);
		const lost = vi.fn();
		setSessionLostHandler(lost);
		setToken('new', true, 8);
		await request('POST', '/auth/logout', { token: 'old', keepalive: true });
		const init = (fn.mock.calls as unknown as [string, RequestInit][])[0]![1];
		expect(new Headers(init.headers).get('Authorization')).toBe('Bearer old');
		expect(init.keepalive).toBe(true);
		expect(lost).not.toHaveBeenCalled();
		expect(getToken()).toBe('new');
	});

	it('revokeToken ignores a failure', async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async () => {
				throw new TypeError('offline');
			})
		);
		await expect(revokeToken('old')).resolves.toBeUndefined();
	});
});

describe('a session another tab changed', () => {
	const stored = (token: string, userId: number) => JSON.stringify({ token, user_id: userId });

	it('перед отзывом токена сообщает другим вкладкам об обычном выходе', async () => {
		setToken('one', true, 7);
		let atRequest: string | null = 'pending';
		let header: string | null = null;
		vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
			atRequest = localStorage.getItem('mw.session');
			header = new Headers(init.headers).get('Authorization');
			return new Response(null, { status: 204 });
		});
		await logout();
		expect(atRequest).toBeNull();
		expect(getToken()).toBeNull();
		expect(header).toBe('Bearer one');
	});

	it('401 до события storage различает выход в другой вкладке и истечение срока', async () => {
		const lost = vi.fn();
		const expired = vi.fn();
		setSessionLostHandler(lost);
		setUnauthenticatedHandler(expired);
		setToken('one', true, 7);
		stubFetch(401, { code: 'unauthenticated' });
		const pending = request('GET', '/orders/1');
		localStorage.removeItem('mw.session');
		await expect(pending).rejects.toMatchObject({ status: 401 });
		expect(lost).toHaveBeenCalledWith('changed', 'one');
		expect(expired).not.toHaveBeenCalled();
	});

	it('устаревший 401 не гасит новый вход того же сотрудника в соседней вкладке', async () => {
		const expired = vi.fn();
		setUnauthenticatedHandler(expired);
		setToken('one', true, 7);
		stubFetch(401, { code: 'unauthenticated' });
		const pending = request('GET', '/orders/1');
		localStorage.setItem('mw.session', stored('two', 7));
		await expect(pending).rejects.toMatchObject({ status: 401 });
		expect(getToken()).toBe('two');
		expect(expired).not.toHaveBeenCalled();
	});

	it('another user: nothing is sent, not even under that tab’s token, and the session ends here', async () => {
		const fn = stubFetch(200, {});
		const lost = vi.fn();
		const unauthenticated = vi.fn();
		setSessionLostHandler(lost);
		setUnauthenticatedHandler(unauthenticated);
		setToken('a', true, 7);
		// Another tab signed out and in as someone else; this page has not heard of it yet.
		localStorage.setItem('mw.session', stored('b', 8));
		await expect(request('PATCH', '/orders/1', { body: {} })).rejects.toMatchObject({
			status: 401,
			code: 'unauthenticated'
		});
		expect(fn).not.toHaveBeenCalled();
		expect(lost).toHaveBeenCalledOnce();
		// Not the handler of an expired session: it would take the other tab's token from the storage.
		expect(unauthenticated).not.toHaveBeenCalled();
		expect(getToken()).toBeNull();
		expect(localStorage.getItem('mw.session')).toBe(stored('b', 8));
	});

	it('the same user signed in again: the request goes with the new token', async () => {
		const fn = stubFetch(200, {});
		const lost = vi.fn();
		setSessionLostHandler(lost);
		setToken('a', true, 7);
		localStorage.setItem('mw.session', stored('b', 7));
		await request('PATCH', '/orders/1', { body: {} });
		const init = (fn.mock.calls as unknown as [string, RequestInit][])[0]![1];
		expect(new Headers(init.headers).get('Authorization')).toBe('Bearer b');
		expect(lost).not.toHaveBeenCalled();
	});

	it('a page without a session sends no token, though another tab signed in', async () => {
		const fn = stubFetch(200, {});
		localStorage.setItem('mw.session', stored('b', 8));
		await request('GET', '/server-info');
		const init = (fn.mock.calls as unknown as [string, RequestInit][])[0]![1];
		expect(new Headers(init.headers).get('Authorization')).toBeNull();
	});
});

describe('apiUrl', () => {
	it('repeats array keys and skips empty values', () => {
		expect(
			apiUrl('/orders', { status_ids: [1, 2], query: '', limit: 50, point: null, none: undefined })
		).toBe('/api/v1/orders?status_ids=1&status_ids=2&query=&limit=50');
	});
	it('has no question mark without parameters', () => {
		expect(apiUrl('/orders', {})).toBe('/api/v1/orders');
	});
});

describe('request keepalive', () => {
	it('passes keepalive to fetch only when asked', async () => {
		const fn = stubFetch(204, undefined);
		await request('DELETE', '/attachments/1', { keepalive: true });
		await request('DELETE', '/attachments/2');
		const calls = fn.mock.calls as unknown as [string, RequestInit][];
		expect(calls[0]![1].keepalive).toBe(true);
		expect(calls[1]![1].keepalive).toBeFalsy();
	});
});

describe('request', () => {
	it.each([
		['GET', () => request('GET', '/x')],
		['DELETE', () => request('DELETE', '/x')],
		['upload', () => upload('/x', new Blob(['file']))]
	] as const)(
		'успешный ответ не в формате JSON — ошибка с неизвестным результатом записи (%s)',
		async (_method, send) => {
			vi.stubGlobal('fetch', async () => new Response('<html>Ошибка прокси</html>'));
			const error = await send().catch((e: unknown) => e);
			expect(error).toBeInstanceOf(Error);
			expect(error).not.toBeInstanceOf(ApiError);
			expect(errorMessage(error)).toBe(ru.api.failed);
			expect(uncertainWrite(error)).toBe(true);
			expect(operationOf(error)).toMatch(/^[a-f0-9]{32}$/);
		}
	);

	it('пустой ответ допустим, нечитаемый отказ сохраняет статус сервера', async () => {
		vi.stubGlobal(
			'fetch',
			vi
				.fn()
				.mockResolvedValueOnce(new Response(''))
				.mockResolvedValueOnce(new Response(null, { status: 204 }))
				.mockResolvedValueOnce(new Response('<html>', { status: 503 }))
		);
		await expect(request('DELETE', '/x')).resolves.toBeUndefined();
		await expect(request('DELETE', '/x')).resolves.toBeUndefined();
		await expect(request('DELETE', '/x')).rejects.toMatchObject({
			status: 503,
			message: ru.api.failed
		});
	});

	it.each([
		['text', () => request('GET', '/x')],
		['blob', () => requestFile('/x')],
		['preview', () => requestPreview('/x', 'ticket', new AbortController().signal, 5)]
	] as const)(
		'обрыв при чтении ответа — сетевая ошибка, отмена сохраняется (%s)',
		async (_kind, read) => {
			let failure: Error | DOMException = new TypeError('Сеть недоступна');
			vi.stubGlobal(
				'fetch',
				async () =>
					new Response(
						new ReadableStream({
							start(controller) {
								controller.error(failure);
							}
						})
					)
			);
			const error = await read().catch((e: unknown) => e);
			expect(error).toMatchObject({ status: 0, code: 'network', message: ru.api.offline });
			expect(operationOf(error)).toMatch(/^[a-f0-9]{32}$/);
			failure = new DOMException('Отмена', 'AbortError');
			await expect(read()).rejects.toBe(failure);
		}
	);

	it('предпросмотр оставляет ошибку лимита и сообщение об отсутствующем теле', async () => {
		vi.stubGlobal(
			'fetch',
			vi
				.fn()
				.mockResolvedValueOnce(new Response('123456'))
				.mockResolvedValueOnce(new Response(null))
		);
		const preview = () => requestPreview('/x', 'ticket', new AbortController().signal, 5);
		await expect(preview()).rejects.toMatchObject({ status: 413, code: 'validation' });
		await expect(preview()).rejects.toThrow(ru.folders.previewFailed);
	});

	it('сохраняет готовую ошибку API при отказе транспорта', async () => {
		const failure = new ApiError(403, 'forbidden', 'Нет права', null);
		vi.stubGlobal('fetch', vi.fn().mockRejectedValue(failure));
		await expect(request('GET', '/x')).rejects.toBe(failure);
	});

	it('throws ApiError with the server body', async () => {
		stubFetch(409, {
			code: 'conflict',
			message: 'Заказ изменили',
			fields: [],
			current_version: 7,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		});
		await expect(request('PATCH', '/orders/1')).rejects.toMatchObject({
			status: 409,
			code: 'conflict',
			message: 'Заказ изменили',
			body: { current_version: 7 }
		});
	});
	it('maps a network failure to code network', async () => {
		vi.stubGlobal('fetch', () => Promise.reject(new TypeError('Failed to fetch')));
		const error = await request('GET', '/x').catch((e: unknown) => e);
		expect(error).toBeInstanceOf(ApiError);
		expect(error).toMatchObject({ status: 0, code: 'network', message: 'Нет связи с сервером' });
	});
	it('rethrows an abort instead of calling it a network failure', async () => {
		vi.stubGlobal('fetch', () => Promise.reject(new DOMException('Aborted', 'AbortError')));
		await expect(request('GET', '/x')).rejects.toMatchObject({ name: 'AbortError' });
	});
	it('sends the bearer token and calls the 401 handler once', async () => {
		const handler = vi.fn();
		setUnauthenticatedHandler(handler);
		setToken('tok', true, 1);
		const fn = stubFetch(401, {
			code: 'unauthenticated',
			message: 'Войдите',
			fields: [],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		});
		await expect(request('GET', '/orders')).rejects.toMatchObject({ status: 401 });
		expect(handler).toHaveBeenCalledTimes(1);
		const init = (fn.mock.calls[0] as unknown as [string, RequestInit])[1];
		expect(new Headers(init.headers).get('Authorization')).toBe('Bearer tok');
	});
	it('запоздавший 401 фонового запроса после выхода не прерывает новый сеанс', async () => {
		const handler = vi.fn();
		setUnauthenticatedHandler(handler);
		setToken('first', true, 1);
		stubFetch(401, { code: 'unauthenticated', message: 'Войдите' });
		const old = request('GET', '/orders/7/payments');
		clearToken();
		setToken('second', true, 2);
		await expect(old).rejects.toMatchObject({ status: 401 });
		expect(handler).not.toHaveBeenCalled();
		expect(getToken()).toBe('second');
	});
	it('a quiet request leaves a 401 to its caller: the session handler is not called', async () => {
		const handler = vi.fn();
		setUnauthenticatedHandler(handler);
		stubFetch(401, {
			code: 'unauthenticated',
			message: 'Войдите',
			fields: [],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		});
		await expect(
			request('GET', '/legacy-import/current', { quietUnauthenticated: true })
		).rejects.toMatchObject({ status: 401 });
		expect(handler).not.toHaveBeenCalled();
	});
	it('does not call the 401 handler for the login request', async () => {
		const handler = vi.fn();
		setUnauthenticatedHandler(handler);
		stubFetch(401, {
			code: 'invalid_credentials',
			message: 'Неверный пароль',
			fields: [],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		});
		await expect(request('POST', '/auth/login', { body: {} })).rejects.toMatchObject({
			code: 'invalid_credentials'
		});
		expect(handler).not.toHaveBeenCalled();
	});
	it('encodes a JSON body with the content type, GET sends none', async () => {
		const fn = stubFetch(200, { ok: 1 });
		await request('POST', '/x', { body: { a: 1 } });
		await request('GET', '/x', { body: { a: 1 } });
		const [, post] = fn.mock.calls[0] as unknown as [string, RequestInit];
		const [, get] = fn.mock.calls[1] as unknown as [string, RequestInit];
		expect(post.body).toBe('{"a":1}');
		expect(new Headers(post.headers).get('Content-Type')).toBe('application/json');
		expect(get.body).toBeUndefined();
	});
	it('a changing request without a body still says JSON: the server refuses it otherwise', async () => {
		const fn = stubFetch(200, { ok: 1 });
		await request('POST', '/orders/1/issue', { query: { version: 3 } });
		await request('GET', '/x');
		const [, post] = fn.mock.calls[0] as unknown as [string, RequestInit];
		const [, get] = fn.mock.calls[1] as unknown as [string, RequestInit];
		expect(new Headers(post.headers).get('Content-Type')).toBe('application/json');
		expect(post.body).toBeUndefined();
		expect(new Headers(get.headers).get('Content-Type')).toBeNull();
	});
	it('returns undefined for 204 and empty bodies', async () => {
		stubFetch(204, undefined);
		expect(await request('DELETE', '/x')).toBeUndefined();
		stubFetch(200, undefined);
		expect(await request('GET', '/x')).toBeUndefined();
	});
	it('falls back to a generic error for a non-JSON error body', async () => {
		vi.stubGlobal('fetch', async () => new Response('<html>', { status: 502 }));
		await expect(request('GET', '/x')).rejects.toMatchObject({ status: 502, body: null });
	});
});

describe('errorMessage', () => {
	it('is the message of an API error, a general text for anything else', () => {
		expect(errorMessage(new ApiError(0, 'network', 'Нет связи с сервером', null))).toBe(
			'Нет связи с сервером'
		);
		expect(errorMessage(new TypeError('x is undefined'))).toBe('Не удалось выполнить запрос');
	});
});

describe('the name of a file the server sends', () => {
	it('is read from Content-Disposition: a plain name, a quoted one, the UTF-8 one first', () => {
		expect(fileNameOf('inline; filename="akt-priema-42.pdf"')).toBe('akt-priema-42.pdf');
		expect(fileNameOf('attachment; filename=naklejka.pdf')).toBe('naklejka.pdf');
		// RFC 5987: an attachment's own name, percent-encoded, wins over the ASCII one.
		expect(
			fileNameOf(
				'attachment; filename="a.pdf"; filename*=UTF-8\'\'%D0%B0%D0%BA%D1%82%20%E2%84%961.pdf'
			)
		).toBe('акт №1.pdf');
	});

	it('is null without the header, without a name or with a name that does not decode', () => {
		expect(fileNameOf(null)).toBeNull();
		expect(fileNameOf('inline')).toBeNull();
		expect(fileNameOf('inline; filename=""')).toBeNull();
		expect(fileNameOf("attachment; filename*=UTF-8''%E0%A4%A")).toBeNull();
	});

	it('keeps only the name: a path in it, plain or percent-encoded, does not reach the download', () => {
		expect(fileNameOf('attachment; filename="../../x.pdf"')).toBe('x.pdf');
		expect(fileNameOf('attachment; filename="..\\..\\x.pdf"')).toBe('x.pdf');
		expect(fileNameOf("attachment; filename*=UTF-8''..%2F..%2Fx.pdf")).toBe('x.pdf');
		expect(fileNameOf("attachment; filename*=UTF-8''..%5C..%5Cx.pdf")).toBe('x.pdf');
		expect(fileNameOf("attachment; filename*=UTF-8''%2Fetc%2Fpasswd")).toBe('passwd');
	});

	it('a name that is only a path is no name', () => {
		expect(fileNameOf('attachment; filename=".."')).toBeNull();
		expect(fileNameOf('attachment; filename="."')).toBeNull();
		expect(fileNameOf('attachment; filename="docs/.."')).toBeNull();
		expect(fileNameOf('attachment; filename="docs/"')).toBeNull();
		expect(fileNameOf("attachment; filename*=UTF-8''%2E%2E")).toBeNull();
		expect(fileNameOf("attachment; filename*=UTF-8''a%2F%2E%2E")).toBeNull();
	});

	it.each([
		['0', 0],
		['2', 2],
		['4294967295', 4294967295],
		[null, undefined],
		['', undefined],
		['-1', undefined],
		['+1', undefined],
		['1.5', undefined],
		['1, 1', undefined],
		['4294967296', undefined]
	])('читает один целочисленный X-MW-Split-Acts из PDF (%s)', async (value, expected) => {
		const headers = new Headers({ 'Content-Type': 'application/pdf' });
		if (value !== null) headers.set('X-MW-Split-Acts', value);
		vi.stubGlobal('fetch', async () => new Response('%PDF', { headers }));
		const file = await requestFile('/documents/intake_act');
		expect(file.splitActs).toBe(expected);
		expect(await file.blob.text()).toBe('%PDF');
	});

	it('comes with the file: the body as a blob and the name of its header', async () => {
		vi.stubGlobal(
			'fetch',
			async () =>
				new Response('%PDF', {
					status: 200,
					headers: {
						'Content-Type': 'application/pdf',
						'Content-Disposition': 'inline; filename="akt-vydachi-7.pdf"'
					}
				})
		);
		const file = await requestFile('/orders/7/documents/issue_act', { query: { format: 'pdf' } });
		expect(file.filename).toBe('akt-vydachi-7.pdf');
		expect(await file.blob.text()).toBe('%PDF');
	});
});

// What the server sends for a refusal of the data: the top line is general, the reason is in the field.
const VALIDATION_BODY = {
	code: 'validation' as const,
	message: 'Проверьте введённые данные',
	fields: [
		{
			field: 'rows',
			code: 'too_many_rows',
			message: 'Слишком много строк для одного файла — не больше 50 000, сузьте выборку'
		}
	],
	current_version: null,
	permission: null,
	retry_after_secs: null,
	diagnostics: []
};

describe('errorReason', () => {
	it('is the text of the first field of a refusal, not the general line', () => {
		const e = new ApiError(422, 'validation', VALIDATION_BODY.message, VALIDATION_BODY);
		expect(errorReason(e)).toBe(VALIDATION_BODY.fields[0]!.message);
	});

	it('показывает сообщение прокси, даже если в ответе нет списка ошибок полей', async () => {
		stubFetch(503, { code: 'unavailable', message: 'Сервис временно недоступен' });
		const message = await request('GET', '/assignments').catch(errorReason);
		expect(message).toBe('Сервис временно недоступен');
	});

	it('is the message of any other error', () => {
		expect(errorReason(new ApiError(0, 'network', 'Нет связи с сервером', null))).toBe(
			'Нет связи с сервером'
		);
		expect(errorReason(new Error('x'))).toBe(errorMessage(new Error('x')));
	});
});
