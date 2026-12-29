import type { ErrorBody } from '$api/ErrorBody';
import type { ErrorCode } from '$api/ErrorCode';
import { ru } from '#lib/i18n/ru.js';
import { causeText } from '#lib/support/cause.js';
import {
	withOperation,
	operationOf,
	currentSupport,
	beginSupportRequest,
	eventLabel,
	supportId,
	trace,
	type SupportEvent
} from '#lib/support/journal.js';
import { followStorage, getToken, loseSession } from './session.js';

type Scalar = string | number | boolean;
export type Query = Record<string, Scalar | null | undefined | (string | number)[]>;
export type Method = 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE';

const BASE = '/api/v1';

export class ApiError extends Error {
	status: number;
	code: ErrorCode | 'network';
	body: ErrorBody | null;
	constructor(
		status: number,
		code: ErrorCode | 'network',
		message: string,
		body: ErrorBody | null
	) {
		super(message);
		this.name = 'ApiError';
		this.status = status;
		this.code = code;
		this.body = body;
	}
}

/** Text for a toast or a form: the server's message, or a general one for anything else. */
export function errorMessage(e: unknown): string {
	return e instanceof ApiError && e.message ? e.message : ru.api.failed;
}

/**
 * The reason of a refusal for a toast: a refused value (`validation`) comes with the general line
 * «Проверьте введённые данные» and the real reason in its first field; any other error is `errorMessage`.
 */
export function errorReason(e: unknown): string {
	const reason = e instanceof ApiError ? e.body?.fields?.[0]?.message : undefined;
	return reason || errorMessage(e);
}

let onUnauthenticated: () => void = () => {};

export function setUnauthenticatedHandler(fn: () => void): void {
	onUnauthenticated = fn;
}

/**
 * A 401 of a `quietUnauthenticated` request that its caller has made sense of (a notice for the login page
 * queued first): the session ends after all, as on any other 401.
 */
export function signInAgain(): void {
	onUnauthenticated();
}

export function apiUrl(path: string, query?: Query): string {
	const params = new URLSearchParams();
	for (const [key, value] of Object.entries(query ?? {})) {
		if (value === null || value === undefined) continue;
		if (Array.isArray(value)) for (const item of value) params.append(key, String(item));
		else params.append(key, String(value));
	}
	const qs = params.toString();
	return `${BASE}${path}${qs ? `?${qs}` : ''}`;
}

type Finish = (data?: unknown, reason?: string) => void;
const pending = new WeakMap<Response, Finish>();

function transportError(error: unknown, id?: string) {
	if (
		error instanceof ApiError ||
		((error instanceof Error || error instanceof DOMException) && error.name === 'AbortError')
	)
		return error;
	return withOperation(new ApiError(0, 'network', ru.api.offline, null), id);
}

async function readBody(response: Response): Promise<unknown> {
	const finish = pending.get(response);
	let text: string;
	try {
		text = await response.text();
	} catch (error) {
		finish?.(undefined, 'чтение ответа · ' + causeText(error));
		throw transportError(error, operationOf(response));
	}
	let data: unknown;
	try {
		if (text) data = JSON.parse(text);
	} catch (error) {
		finish?.(undefined, 'разбор JSON · ' + causeText(error));
		// Прокси мог вернуть страницу ошибки с HTTP 200. Результат записи неизвестен.
		if (response.ok) throw withOperation(new Error(ru.api.failed), operationOf(response));
		return undefined;
	}
	finish?.(data);
	return data;
}

// Сводка результата нужна и при HTTP 200. Данные записей и файлов не сериализуем.
function describeResult(data: unknown, response: Response) {
	const parts: string[] = [];
	if (data instanceof Blob) {
		parts.push(data.type || response.headers.get('Content-Type') || 'Файл', data.size + ' байт');
	} else if (Array.isArray(data)) {
		parts.push('Записей ' + data.length);
	} else if (data && typeof data === 'object') {
		const result = data as Record<string, unknown>;
		for (const key of [
			'id',
			'version',
			'order_id',
			'client_id',
			'status',
			'state',
			'ok',
			'items',
			'rows',
			'total',
			'count',
			'has_more'
		]) {
			const value = result[key];
			if (Array.isArray(value)) parts.push(key + '=' + value.length);
			else if (typeof value === 'number' || typeof value === 'boolean' || typeof value === 'string')
				parts.push(key + '=' + value);
		}
	}
	return parts.length ? 'Результат · ' + parts.join(' · ') : '';
}

function describeFailure(data: unknown) {
	if (!data || typeof data !== 'object' || !('code' in data)) return 'Причина недоступна';
	const body = data as ErrorBody;
	const parts = [body.code, body.message];
	if (Array.isArray(body.fields))
		for (const field of body.fields)
			if (field) parts.push([field.field, field.code, field.message].join(' · '));
	if (Array.isArray(body.diagnostics)) {
		for (const diagnostic of body.diagnostics) {
			const place = diagnostic?.place;
			if (place && Array.isArray(place.block))
				parts.push(
					'Typst · блок ' +
						place.block.join('.') +
						' · строка ' +
						place.line +
						' · столбец ' +
						place.column
				);
			if (diagnostic?.message) parts.push(diagnostic.message);
			if (Array.isArray(diagnostic?.hints))
				for (const hint of diagnostic.hints) parts.push('Подсказка · ' + hint);
		}
	}
	if (body.current_version != null) parts.push('Текущая версия ' + body.current_version);
	if (body.permission) parts.push('Право ' + body.permission);
	if (body.retry_after_secs != null) parts.push('Повтор через ' + body.retry_after_secs + ' с');
	return parts.filter(Boolean).join(' · ');
}

/**
 * The headers of a request of this page's session, with what another tab did to it: a new token of the
 * same user is taken up; when that tab ended the session (signed out, or in as another user) nothing is
 * sent and the session ends here too.
 */
function authHeaders(explicit?: string | null): Headers {
	if (explicit === null) return new Headers();
	// A request with a token of its own (revoking a lost session) is not this page's session.
	if (explicit !== undefined) return new Headers({ Authorization: `Bearer ${explicit}` });
	const token = currentSessionToken();
	const headers = new Headers();
	if (token) headers.set('Authorization', `Bearer ${token}`);
	return headers;
}

/** Сеанс, которым будет отправлен запрос после синхронизации с другими вкладками. */
export function currentSessionToken(): string | null {
	if (followStorage()) {
		loseSession();
		throw new ApiError(401, 'unauthenticated', ru.auth.sessionChanged, null);
	}
	return getToken();
}

// Для сети и телефона дополнительно показываем назначение запроса.
const supportRequests = new Map<string, SupportEvent>([
	['/server-info', 'serverInfo'],
	['/mobile/tickets', 'ticketRequest'],
	['/mobile/status', 'ticketStatus'],
	['/mobile/revoke', 'ticketRevoke'],
	['/mobile/camera', 'cameraRequest'],
	['/mobile/login', 'loginRequest'],
	['/mobile/photos', 'photoRequest']
]);

async function send(
	method: Method,
	path: string,
	query: Query | undefined,
	init: { headers: Headers; body?: BodyInit; signal?: AbortSignal; keepalive?: boolean },
	previewTicket?: string
): Promise<Response> {
	const id = supportId();
	const accept = beginSupportRequest();
	let current = currentSupport();
	const token = getToken();
	const start = performance.now();
	const event = supportRequests.get(path);
	const def = event && eventLabel(event);
	const url = apiUrl(path, query);
	const header = 'X-MW-Request-Id';
	init.headers.set(header, id);
	function report(response?: Response, data?: unknown, reason?: string) {
		if (
			!current() ||
			init.signal?.aborted ||
			getToken() !== token ||
			path === '/auth/logout' ||
			path === '/support/diagnostics'
		)
			return;
		if (
			event?.startsWith('ticket') &&
			init.headers.get('Authorization') !== (token ? 'Bearer ' + token : null)
		)
			return;
		try {
			const echoed = response?.headers?.get(header);
			const requestId = echoed && /^[a-f0-9]{32}$/.test(echoed) ? echoed : id;
			const address = new URL(url, location.href);
			// Ошибка разбора JSON может цитировать ячейку, макет или ключ повтора.
			const privateLabels = path.startsWith('/labels/');
			const privateStock =
				path.startsWith('/stock/catalog/') ||
				path.startsWith('/stock/load/') ||
				path === '/stock/entries';
			const parts = [
				def?.message,
				response ? 'HTTP ' + response.status : ru.support.noResponse,
				method +
					' ' +
					address.origin +
					address.pathname +
					(privateStock || privateLabels ? '' : address.search)
			];
			if (privateLabels) {
				if (reason) parts.push('Не удалось передать или прочитать данные этикетки');
			} else if (privateStock) {
				if (reason) parts.push('Не удалось передать или прочитать данные склада');
			} else {
				if (init.body instanceof Blob)
					parts.push(
						[
							init.body instanceof File ? init.body.name : '',
							init.body.type,
							init.body.size + ' байт'
						]
							.filter(Boolean)
							.join(' · ')
					);
				if (typeof init.body === 'string') {
					const version = /"version"\s*:\s*(\d+)/.exec(init.body)?.[1];
					if (version) parts.push('Отправлена версия ' + version);
				}
				if (reason) parts.push(reason);
				else if (!response?.ok) parts.push(describeFailure(data));
				else parts.push(describeResult(data, response));
			}
			const fallback = response?.headers?.get('X-MW-Support-Error') === '1';
			if (fallback)
				parts.push(
					path.startsWith('/legacy-import/')
						? 'Ошибка импорта базы'
						: 'Ошибка формирования документа · использован запасной вариант'
				);
			const failed = fallback || !!reason || !response?.ok;
			parts.push('длительность ' + Math.round(performance.now() - start) + ' мс');
			trace(
				def?.section ?? 'api',
				parts.filter(Boolean).join(' · '),
				failed,
				id,
				requestId,
				method === 'GET' || event === 'ticketStatus'
			);
		} catch {
			/* Ошибка диагностики не меняет результат запроса. */
		}
	}
	try {
		const response = await fetch(
			previewTicket === undefined ? url : apiUrl(path, { ticket: previewTicket }),
			{ method, ...init }
		);
		if (!init.signal?.aborted && token === getToken() && accept(response.headers)) {
			current = currentSupport();
			pending.set(response, (data, reason) => report(response, data, reason));
		}
		return withOperation(response, id);
	} catch (error) {
		const failure = transportError(error, id);
		if (failure.name === 'AbortError') throw failure;
		if (!init.signal?.aborted && token === getToken() && accept())
			report(undefined, undefined, 'Сеть · ' + causeText(error));
		throw failure;
	}
}

async function readFile(response: Response, read: () => Promise<Blob>) {
	try {
		const blob = await read();
		pending.get(response)?.(blob);
		return blob;
	} catch (error) {
		pending.get(response)?.(undefined, 'чтение файла · ' + causeText(error));
		if (error instanceof Error && error.message === ru.folders.previewFailed) throw error;
		throw transportError(error, operationOf(response));
	}
}

/**
 * Turns a failed response into an ApiError (and tells the session about a 401, unless the request is
 * `quiet`: its caller handles that itself).
 */
async function fail(
	response: Response,
	method: Method,
	path: string,
	headers: Headers,
	quiet = false
): Promise<never> {
	// Отказ в доступе к архиву действует уже с момента получения статуса.
	// Прерванное чтение тела не превращает его в обычную потерю связи.
	const data = await readBody(response).catch((error: unknown) => {
		if (path === '/support/diagnostics' && (response.status === 401 || response.status === 403))
			return undefined;
		throw error;
	});
	const isBody = typeof data === 'object' && data !== null && 'code' in data;
	const errorBody = isBody ? (data as ErrorBody) : null;
	// Во время фонового запроса могли выйти или сменить пользователя в другой вкладке.
	const token = getToken();
	if (
		response.status === 401 &&
		!quiet &&
		headers.get('Authorization') === (token ? `Bearer ${token}` : null) &&
		!(method === 'POST' && path === '/auth/login')
	) {
		// В другой вкладке успели выйти или войти заново, но событие storage ещё в пути.
		if (followStorage()) loseSession();
		else if (getToken() === token) onUnauthenticated();
	}
	throw withOperation(
		new ApiError(
			response.status,
			errorBody?.code ?? 'internal',
			errorBody?.message || ru.api.failed,
			errorBody
		),
		headers.get('X-MW-Request-Id') ?? undefined
	);
}

export interface RequestOptions {
	query?: Query;
	body?: unknown;
	signal?: AbortSignal;
	/** The request outlives the page (a deletion sent as the page is left). */
	keepalive?: boolean;
	/**
	 * A 401 does not end the session of the program: the caller makes sense of it. The progress of an
	 * import: the base it has just written has users of its own, and the screen asks one of them to sign in.
	 */
	quietUnauthenticated?: boolean;
	/** Указанный токен заменяет сеанс вкладки. null — публичный запрос без авторизации. */
	token?: string | null;
}

/** Like `request`, with the answer's headers. */
export async function requestWithHeaders<T>(
	method: Method,
	path: string,
	opts: RequestOptions = {}
): Promise<{ data: T; headers: Headers }> {
	const headers = authHeaders(opts.token);
	let body: string | undefined;
	// The server takes changing requests only as JSON, an empty one too (a page of another site cannot
	// send that without CORS).
	if (method !== 'GET') headers.set('Content-Type', 'application/json');
	if (opts.body !== undefined && method !== 'GET') body = JSON.stringify(opts.body);
	const response = await send(method, path, opts.query, {
		headers,
		body,
		signal: opts.signal,
		keepalive: opts.keepalive
	});
	if (!response.ok)
		return fail(response, method, path, headers, opts.token === null || opts.quietUnauthenticated);
	return { data: (await readBody(response)) as T, headers: response.headers };
}

export async function request<T>(
	method: Method,
	path: string,
	opts: RequestOptions = {}
): Promise<T> {
	return (await requestWithHeaders<T>(method, path, opts)).data;
}

/** Sends a file as raw bytes (`application/octet-stream`: the one non-JSON type the server takes). */
export async function upload<T>(
	path: string,
	body: Blob,
	query?: Query,
	method: 'POST' | 'PUT' = 'POST',
	/** Разовое разрешение камеры независимо от сеанса вкладки. */
	token?: string,
	signal?: AbortSignal
): Promise<T> {
	const headers = authHeaders(token);
	headers.set('Content-Type', 'application/octet-stream');
	const response = await send(method, path, query, { headers, body, signal });
	if (!response.ok) return fail(response, method, path, headers, token !== undefined);
	return (await readBody(response)) as T;
}

/**
 * Only the name of a file, never a path: what follows the last `/` or `\`. Nothing, `.` or `..` is no
 * name. A download named «../../x.pdf» stays in the folder it is saved to.
 */
function baseName(name: string): string | null {
	const base = name.split(/[/\\]/).pop()?.trim() ?? '';
	return base === '' || base === '.' || base === '..' ? null : base;
}

/**
 * The name of a file in `Content-Disposition`: `filename*=UTF-8''…` (RFC 5987, an attachment's own name)
 * first, then `filename="…"` or `filename=…`; only its last part (`baseName`). Null when there is none,
 * it does not decode, or it is only a path.
 */
export function fileNameOf(header: string | null): string | null {
	if (header === null) return null;
	const encoded = /filename\*\s*=\s*UTF-8''([^;]+)/i.exec(header)?.[1];
	if (encoded !== undefined) {
		try {
			return baseName(decodeURIComponent(encoded.trim()));
		} catch {
			return null;
		}
	}
	const plain = /filename\s*=\s*(?:"([^"]*)"|([^;]+))/i.exec(header);
	return baseName(plain?.[1] ?? plain?.[2] ?? '');
}

/** A binary response with the name the server gave it (`Content-Disposition`), fetched with the token. */
export async function requestFile(
	path: string,
	opts: { query?: Query; signal?: AbortSignal; body?: unknown } = {}
): Promise<{ blob: Blob; filename: string | null; splitActs?: number }> {
	// With a body the file is asked by POST, as JSON (a batch of documents).
	const method: Method = opts.body === undefined ? 'GET' : 'POST';
	const headers = authHeaders();
	if (method === 'POST') headers.set('Content-Type', 'application/json');
	const response = await send(method, path, opts.query, {
		headers,
		body: method === 'POST' ? JSON.stringify(opts.body) : undefined,
		signal: opts.signal
	});
	if (!response.ok) return fail(response, method, path, headers);
	// Старый сервер и обычные файлы не присылают счётчик. Повторные
	// заголовки fetch объединяет через запятую, их тоже пропускаем.
	const value = response.headers.get('X-MW-Split-Acts');
	const splitActs = value !== null && /^\d+$/.test(value) ? Number(value) : undefined;
	return {
		blob: await readFile(response, () => response.blob()),
		filename: fileNameOf(response.headers.get('Content-Disposition')),
		...(splitActs !== undefined && splitActs <= 0xffffffff ? { splitActs } : {})
	};
}

/** A binary response (an attachment's file or thumbnail), fetched with the token. */
export async function requestBlob(
	path: string,
	opts: { query?: Query; signal?: AbortSignal } = {}
): Promise<Blob> {
	return (await requestFile(path, opts)).blob;
}

/** У одноразовой ссылки свой допуск. Просроченный билет не завершает сеанс.
 * При передаче через рабочее место длина может быть неизвестна заранее. */
export async function requestPreview(
	path: string,
	ticket: string,
	signal: AbortSignal,
	limit: number
): Promise<Blob> {
	const headers = new Headers();
	const response = await send('GET', path, undefined, { headers, signal }, ticket);
	if (!response.ok) return fail(response, 'GET', path, headers, true);
	return readFile(response, async () => {
		const reader = response.body?.getReader();
		if (!reader) throw new Error(ru.folders.previewFailed);
		let size = 0;
		const parts: BlobPart[] = [];
		if (Number(response.headers.get('Content-Length')) <= limit) {
			while (true) {
				const { value, done } = await reader.read();
				if (done) return new Blob(parts);
				size += value.byteLength;
				if (size > limit) break;
				parts.push(value);
			}
		}
		await reader.cancel();
		throw new ApiError(413, 'validation', ru.folders.previewLimit, null);
	});
}
