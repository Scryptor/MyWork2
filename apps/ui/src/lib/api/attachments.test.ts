import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BLOB_LIFETIME_MS } from '#lib/platform/download.js';
import {
	clearAttachmentCache,
	addOrderFile,
	createOrderFolder,
	deleteOrderFile,
	downloadOrderFile,
	downloadAttachment,
	attachmentUrl,
	MAX_ORIGINAL_BYTES,
	uploadMobilePhoto,
	uploadOrderAttachment
} from './attachments.js';
import { clearToken, getToken, setToken } from './session.js';

let seq = 0;
const created: string[] = [];
const revoked: string[] = [];

function stubFetch(handler: (url: string, init: RequestInit) => Response | Promise<Response>) {
	const fn = vi.fn(async (url: string, init: RequestInit) => handler(url, init));
	vi.stubGlobal('fetch', fn);
	return fn;
}

beforeEach(() => {
	seq = 0;
	created.length = 0;
	clearAttachmentCache();
	revoked.length = 0;
	URL.createObjectURL = () => {
		const u = `blob:test/${++seq}`;
		created.push(u);
		return u;
	};
	URL.revokeObjectURL = (u: string) => void revoked.push(u);
});
afterEach(() => {
	vi.unstubAllGlobals();
	clearToken();
});

describe('attachmentUrl', () => {
	it('a picture still on its way when the cache is cleared does not enter the next cache', async () => {
		let answer: (r: Response) => void = () => {};
		const fetchFn = stubFetch(() => new Promise<Response>((resolve) => (answer = resolve)));
		const first = attachmentUrl(7, 'thumb');
		// The user signs out while the picture is loading.
		clearAttachmentCache();
		answer(new Response('first user'));
		const url = await first;
		await new Promise((r) => setTimeout(r, 0));
		// The address of the first user's picture is revoked, and not served to the next user.
		expect(revoked).toContain(url);
		fetchFn.mockImplementation(async () => new Response('second user'));
		const next = await attachmentUrl(7, 'thumb');
		expect(next).not.toBe(url);
		expect(fetchFn).toHaveBeenCalledTimes(2);
	});
	it('fetches once and serves the second request from the cache', async () => {
		const fetchFn = stubFetch(() => new Response('img'));
		const a = await attachmentUrl(1, 'thumb');
		const b = await attachmentUrl(1, 'thumb');
		expect(a).toBe(b);
		expect(a.startsWith('blob:')).toBe(true);
		expect(fetchFn).toHaveBeenCalledOnce();
		expect(fetchFn.mock.calls[0]![0]).toBe('/api/v1/attachments/1/thumb');
	});
	it('shares one request between concurrent callers', async () => {
		const fetchFn = stubFetch(() => new Response('img'));
		const [a, b] = await Promise.all([attachmentUrl(2, 'file'), attachmentUrl(2, 'file')]);
		expect(a).toBe(b);
		expect(fetchFn).toHaveBeenCalledOnce();
	});
	it('keeps variants apart and sends the token', async () => {
		setToken('tok', false, 1);
		const fetchFn = stubFetch(() => new Response('img'));
		await attachmentUrl(3, 'thumb');
		await attachmentUrl(3, 'file');
		expect(fetchFn).toHaveBeenCalledTimes(2);
		const headers = fetchFn.mock.calls[0]![1].headers as Headers;
		expect(headers.get('Authorization')).toBe('Bearer tok');
	});
	it('does not cache a failure', async () => {
		let ok = false;
		const fetchFn = stubFetch(() =>
			ok
				? new Response('img')
				: new Response(JSON.stringify({ code: 'not_found', message: 'нет' }), { status: 404 })
		);
		await expect(attachmentUrl(4, 'thumb')).rejects.toBeTruthy();
		ok = true;
		await expect(attachmentUrl(4, 'thumb')).resolves.toMatch(/^blob:/);
		expect(fetchFn).toHaveBeenCalledTimes(2);
	});
	it('evicts the least recently used entry and revokes its URL after 200', async () => {
		stubFetch(() => new Response('img'));
		const first = await attachmentUrl(1, 'thumb');
		for (let id = 2; id <= 200; id++) await attachmentUrl(id, 'thumb');
		expect(revoked).toEqual([]);
		await attachmentUrl(201, 'thumb');
		expect(revoked).toEqual([first]);
	});
	it('a hit makes the entry recent', async () => {
		stubFetch(() => new Response('img'));
		const first = await attachmentUrl(1, 'thumb');
		const second = await attachmentUrl(2, 'thumb');
		for (let id = 3; id <= 200; id++) await attachmentUrl(id, 'thumb');
		await attachmentUrl(1, 'thumb');
		await attachmentUrl(201, 'thumb');
		expect(revoked).toEqual([second]);
		expect(revoked).not.toContain(first);
	});
});

it('отправляет только байты и разрешение камеры, сеанс сотрудника не меняется', async () => {
	setToken('employee', false, 1);
	const photo = new File(['test'], 'private.png', { type: 'image/png' });
	const sent = stubFetch(() => new Response(null, { status: 201 }));
	await uploadMobilePhoto('phone', photo);
	const [path, init] = sent.mock.calls[0]!;
	expect(path).toBe('/api/v1/mobile/photos');
	expect(init.method).toBe('POST');
	expect(init.body).toBe(photo);
	expect((init.headers as Headers).get('Content-Type')).toBe('application/octet-stream');
	expect((init.headers as Headers).get('Authorization')).toBe('Bearer phone');
	stubFetch(() => new Response(null, { status: 401 }));
	await expect(uploadMobilePhoto('phone', photo)).rejects.toMatchObject({ status: 401 });
	expect(getToken()).toBe('employee');
});

describe('attachmentUrl limits of the originals', () => {
	const MB = 1024 * 1024;
	const big = (mb: number) => new Response(new Uint8Array(mb * MB));

	it('keeps originals by their volume: 100 MB, the oldest go first with their addresses revoked', async () => {
		expect(MAX_ORIGINAL_BYTES).toBe(100 * MB);
		stubFetch(() => big(40));
		const a = await attachmentUrl(1, 'file');
		const b = await attachmentUrl(2, 'file');
		expect(revoked).toEqual([]);
		// 120 MB do not fit: the oldest is revoked, the other two stay.
		await attachmentUrl(3, 'file');
		expect(revoked).toEqual([a]);
		await attachmentUrl(4, 'file');
		expect(revoked).toEqual([a, b]);
	});

	it('originals do not push thumbnails out, and thumbnails do not push originals out', async () => {
		stubFetch((url) => (url.endsWith('/file') ? big(40) : new Response('t')));
		const original = await attachmentUrl(1, 'file');
		for (let id = 1; id <= 201; id++) await attachmentUrl(id, 'thumb');
		// 200 thumbnails at most: one thumbnail went, the original stays.
		expect(revoked).toHaveLength(1);
		expect(revoked).not.toContain(original);
		await attachmentUrl(2, 'file');
		await attachmentUrl(3, 'file');
		// Only the original that is least recent goes, no thumbnail.
		expect(revoked).toHaveLength(2);
		expect(revoked[1]).toBe(original);
	});

	it('an original over the whole volume is still served, alone in the cache', async () => {
		stubFetch(() => big(120));
		const url = await attachmentUrl(1, 'file');
		expect(url).toMatch(/^blob:/);
		expect(revoked).toEqual([]);
		expect(await attachmentUrl(1, 'file')).toBe(url);
	});
});

describe('uploadOrderAttachment', () => {
	it('posts the bytes as octet-stream with the name in the query', async () => {
		const fetchFn = stubFetch(() => new Response(JSON.stringify({ id: 9 }), { status: 201 }));
		const file = new File(['abc'], 'a b.jpg', { type: 'image/jpeg' });
		await expect(uploadOrderAttachment(5, file)).resolves.toEqual({ id: 9 });
		const [url, init] = fetchFn.mock.calls[0]!;
		expect(url).toBe('/api/v1/orders/5/attachments?name=a+b.jpg');
		expect(init.method).toBe('POST');
		expect((init.headers as Headers).get('Content-Type')).toBe('application/octet-stream');
		expect(init.body).toBe(file);
	});
});

it('отправляет оригинал в папку заказа без преобразования, в том числе изображение', async () => {
	const file = new File(['плата'], 'board #3.png', { type: 'image/png' });
	const sent = stubFetch(() => Response.json({ name: file.name, size: file.size }));
	await addOrderFile(17, file);
	const [url, init] = sent.mock.calls[0]!;
	expect(url).toBe('/api/v1/orders/17/files?name=board+%233.png');
	expect(init.method).toBe('POST');
	expect((init.headers as Headers).get('Content-Type')).toBe('application/octet-stream');
	expect(init.body).toBe(file);
});

it('адрес скачиваемого вложения живёт столько же, сколько у других файлов', async () => {
	vi.useFakeTimers();
	const fetch = stubFetch(() => new Response('Данные'));
	const clicked: string[][] = [];
	const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
		this: HTMLAnchorElement
	) {
		clicked.push([this.href, this.download]);
	});
	try {
		await downloadAttachment({
			id: 9,
			order_id: null,
			client_id: 7,
			stock_item_id: null,
			kind: 'file',
			name: 'акт.txt',
			caption: '',
			content_type: 'text/plain',
			size: 12,
			width: null,
			height: null,
			legacy: false,
			missing: false,
			created_at: '2026-12-10T10:00:00'
		});
		expect(fetch.mock.calls[0]?.[0]).toBe('/api/v1/attachments/9/file');
		expect(clicked).toEqual([['blob:test/1', 'акт.txt']]);
		vi.advanceTimersByTime(1000);
		expect(revoked).toEqual([]);
		vi.advanceTimersByTime(BLOB_LIFETIME_MS - 1000);
		expect(revoked).toEqual(['blob:test/1']);
	} finally {
		click.mockRestore();
		vi.useRealTimers();
	}
});

it('скачивает по одноразовой ссылке, в URL нет токена сотрудника или имени файла', async () => {
	setToken('session', false, 42);
	const sent = stubFetch(() => Response.json('once+1'));
	const clicked: string[][] = [];
	const spy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
		this: HTMLAnchorElement
	) {
		clicked.push([this.getAttribute('href')!, this.download]);
	});
	try {
		await downloadOrderFile(17, 'dir/плата.bin');
	} finally {
		spy.mockRestore();
	}
	expect(sent).toHaveBeenCalledTimes(1);
	const [url, init] = sent.mock.calls[0]!;
	expect(url).toBe('/api/v1/orders/17/download?name=dir%2F%D0%BF%D0%BB%D0%B0%D1%82%D0%B0.bin');
	expect(init.method).toBe('POST');
	expect((init.headers as Headers).get('Authorization')).toBe('Bearer session');
	expect(clicked).toEqual([['/api/v1/orders/17/download?ticket=once%2B1', 'плата.bin']]);
});

it('вложенный путь кодируется целиком при создании папки, добавлении и удалении', async () => {
	const sent = stubFetch(() => Response.json({}));
	await createOrderFolder(4, 'chip #1/v2');
	await addOrderFile(4, new File(['x'], 'v2.bin'), 'chip #1/v2');
	await deleteOrderFile(4, 'chip #1/v2/v2.bin');
	expect(sent.mock.calls.map(([url, opts]) => [opts.method, url])).toEqual([
		['POST', '/api/v1/orders/4/folders?name=chip+%231%2Fv2'],
		['POST', '/api/v1/orders/4/files?name=chip+%231%2Fv2%2Fv2.bin'],
		['DELETE', '/api/v1/orders/4/files?name=chip+%231%2Fv2%2Fv2.bin']
	]);
});
