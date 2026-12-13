import type { Attachment } from '$api/Attachment';
import type { OrderFile } from '$api/OrderFile';
import { onSessionReset, sessionEpoch } from '#lib/app/session-reset.js';
import { apiUrl, request, requestBlob, requestPreview, upload } from './client.js';

export const listOrderAttachments = (orderId: number) =>
	request<Attachment[]>('GET', `/orders/${orderId}/attachments`);

export const uploadOrderAttachment = (orderId: number, file: File) =>
	upload<Attachment>(`/orders/${orderId}/attachments`, file, { name: file.name });

export const listClientAttachments = (clientId: number) =>
	request<Attachment[]>('GET', `/clients/${clientId}/attachments`);

export const listClientFolders = (clientId: number) =>
	request<number[]>('GET', `/clients/${clientId}/folders`);

export const listOrderFiles = (orderId: number) =>
	request<OrderFile[]>('GET', `/orders/${orderId}/files`);

export const createOrderFolder = (orderId: number, name: string) =>
	request<OrderFile>('POST', `/orders/${orderId}/folders`, { query: { name } });

export const addOrderFile = (orderId: number, file: File, path = '', signal?: AbortSignal) =>
	upload<OrderFile>(
		`/orders/${orderId}/files`,
		file,
		{ name: path ? `${path}/${file.name}` : file.name },
		'POST',
		undefined,
		signal
	);

export const deleteOrderFile = (orderId: number, name: string) =>
	request<void>('DELETE', `/orders/${orderId}/files`, { query: { name } });

const downloadPath = (orderId: number) => `/orders/${orderId}/download`;

export async function orderFileTicket(orderId: number, name: string, signal?: AbortSignal) {
	const epoch = sessionEpoch();
	const ticket = await request<string>('POST', downloadPath(orderId), { query: { name }, signal });
	return epoch === sessionEpoch() && !signal?.aborted ? ticket : null;
}

export async function previewOrderFile(orderId: number, name: string, signal: AbortSignal) {
	const ticket = await orderFileTicket(orderId, name, signal);
	if (!ticket) throw new DOMException('', 'AbortError');
	return requestPreview(downloadPath(orderId), ticket, signal, MAX_ORIGINAL_BYTES);
}

/** Браузер пишет на диск сразу, многогигабайтный файл не собирается в памяти окна. */
export async function downloadOrderFile(orderId: number, name: string): Promise<void> {
	const ticket = await orderFileTicket(orderId, name);
	if (!ticket) return;
	const link = document.createElement('a');
	link.href = apiUrl(downloadPath(orderId), { ticket });
	link.download = name.split('/').pop() ?? name;
	document.body.append(link);
	link.click();
	link.remove();
}

/** Устройство не передаёт серверу ни имя файла, ни номер заказа. */
export const uploadMobilePhoto = (token: string, file: Blob) =>
	upload<void>('/mobile/photos', file, undefined, 'POST', token);

export const listDraftAttachments = (key: string) =>
	request<Attachment[]>('GET', `/intake-drafts/${encodeURIComponent(key)}/attachments`);

export const uploadDraftAttachment = (key: string, file: File) =>
	upload<Attachment>(`/intake-drafts/${encodeURIComponent(key)}/attachments`, file, {
		name: file.name
	});

export const discardDraft = (key: string) =>
	request<void>('DELETE', `/intake-drafts/${encodeURIComponent(key)}`);

export const updateAttachmentCaption = (id: number, caption: string) =>
	request<Attachment>('PATCH', `/attachments/${id}`, { body: { caption } });

/** `keepalive`: the page is being left, the request still goes. */
export const deleteAttachment = (id: number, keepalive = false) =>
	request<void>('DELETE', `/attachments/${id}`, { keepalive });

export type AttachmentVariant = 'thumb' | 'file';

/** Thumbnails are small: counted. */
const MAX_THUMBS = 200;
/** Originals vary from kilobytes to many megabytes: counted by volume. */
export const MAX_ORIGINAL_BYTES = 100 * 1024 * 1024;

interface Entry {
	url: string;
	size: number;
}
/** One cache per kind. Insertion order is recency order: a hit moves the entry to the end, eviction takes the first. */
const caches: Record<AttachmentVariant, Map<string, Entry>> = {
	thumb: new Map(),
	file: new Map()
};
const pending = new Map<string, Promise<string>>();
/** Counts the clears: a picture fetched for an earlier user must not enter the cache of the next one. */
let generation = 0;

function evict(variant: AttachmentVariant): void {
	const cache = caches[variant];
	const over = () => {
		if (variant === 'thumb') return cache.size > MAX_THUMBS;
		let total = 0;
		for (const e of cache.values()) total += e.size;
		// An original over the whole volume stays alone: the screen showing it still needs the address.
		return total > MAX_ORIGINAL_BYTES && cache.size > 1;
	};
	while (over()) {
		const oldest = cache.keys().next().value as string;
		URL.revokeObjectURL(cache.get(oldest)!.url);
		cache.delete(oldest);
	}
}

/**
 * A `blob:` address of an attachment's picture. The files need the token, so an `<img src>` cannot point
 * at the API itself. Answers are cached: 200 thumbnails and 100 MB of originals, apart from each other;
 * the least recently used go first and their addresses are revoked. Concurrent requests for one picture
 * share a single fetch; failures are not kept.
 */
export function attachmentUrl(id: number, variant: AttachmentVariant): Promise<string>;
/** Оригинал из рабочей папки не кэшируем, адрес освобождает окно просмотра. */
export function attachmentUrl(blob: Blob): string;
export function attachmentUrl(
	id: number | Blob,
	variant: AttachmentVariant = 'file'
): Promise<string> | string {
	if (typeof id !== 'number') return URL.createObjectURL(id);
	const key = `${id}:${variant}`;
	const cache = caches[variant];
	const hit = cache.get(key);
	if (hit !== undefined) {
		cache.delete(key);
		cache.set(key, hit);
		return Promise.resolve(hit.url);
	}
	const running = pending.get(key);
	if (running) return running;
	const mine = generation;
	const promise = requestBlob(`/attachments/${id}/${variant}`)
		.then((blob) => {
			const url = attachmentUrl(blob);
			// Cleared meanwhile (signed out): the caller of that time gets it, nobody after.
			if (mine !== generation) {
				setTimeout(() => URL.revokeObjectURL(url), 0);
				return url;
			}
			cache.set(key, { url, size: blob.size });
			evict(variant);
			return url;
		})
		.finally(() => {
			if (pending.get(key) === promise) pending.delete(key);
		});
	pending.set(key, promise);
	return promise;
}

/** Saves the original file through a temporary `<a download>`. */
export async function downloadAttachment(a: Attachment): Promise<void> {
	const blob = await requestBlob(`/attachments/${a.id}/file`);
	const url = URL.createObjectURL(blob);
	const link = document.createElement('a');
	link.href = url;
	link.download = a.name;
	document.body.append(link);
	link.click();
	link.remove();
	setTimeout(() => URL.revokeObjectURL(url), 0);
}

/** Drops every cached picture of the user who signed out (and in tests). */
export function clearAttachmentCache(): void {
	for (const cache of Object.values(caches)) {
		for (const e of cache.values()) URL.revokeObjectURL(e.url);
		cache.clear();
	}
	pending.clear();
	generation += 1;
}

onSessionReset(clearAttachmentCache);
