// The photos and files of one order or one intake draft: the list, uploads one after another with a
// «Загружаю…» tile each, captions and deletion. One instance per open order (the panel and the card each
// make their own) or per draft of the intake sheet.
import type { Attachment } from '$api/Attachment';
import type { MobileTarget } from '$api/MobileTarget';
import {
	deleteAttachment,
	listClientAttachments,
	listDraftAttachments,
	listOrderAttachments,
	updateAttachmentCaption,
	uploadClientAttachment,
	uploadDraftAttachment,
	uploadOrderAttachment
} from '#lib/api/attachments.js';
import { ApiError, errorMessage } from '#lib/api/client.js';
import { listStockPhotos, uploadStockPhoto } from '#lib/api/stock.js';
import { onSessionReset, sessionEpoch, trackQueue } from '#lib/app/session-reset.js';
import { undo } from '#lib/app/undo.svelte.js';
import { countLabel } from '#lib/format/plural.js';
import { ru } from '#lib/i18n/ru.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { MAX_STOCK_PHOTOS } from '#lib/stock/fields.js';

/** Pictures taken or chosen in one go. */
export const MAX_PHOTOS_PER_ADD = 10;

/** The attachments of an owner: an order by its number, a draft by its key. */
export interface MediaApi<K = number> {
	list: (owner: K) => Promise<Attachment[]>;
	upload: (owner: K, file: File) => Promise<Attachment>;
	caption: (id: number, caption: string) => Promise<Attachment>;
	/** `keepalive`: sent as the page is left. */
	remove: (id: number, keepalive?: boolean) => Promise<void>;
}

const orderApi: MediaApi<number> = {
	list: listOrderAttachments,
	upload: uploadOrderAttachment,
	caption: updateAttachmentCaption,
	remove: deleteAttachment
};

const clientApi: MediaApi<number> = {
	list: listClientAttachments,
	upload: uploadClientAttachment,
	caption: updateAttachmentCaption,
	remove: deleteAttachment
};

const draftApi: MediaApi<string> = {
	list: listDraftAttachments,
	upload: uploadDraftAttachment,
	caption: updateAttachmentCaption,
	remove: deleteAttachment
};

const stockApi: MediaApi<number> = {
	list: listStockPhotos,
	upload: uploadStockPhoto,
	caption: updateAttachmentCaption,
	remove: deleteAttachment
};

export interface PendingUpload {
	id: string;
	name: string;
	/** A picture: its tile goes among the photos, any other file among the files. */
	photo: boolean;
}

/**
 * The first files of an adding that there is room for (ten by default); the rest are skipped with a
 * toast, `message` by default the limit of one adding.
 */
export function limitPhotos(
	files: File[],
	room = MAX_PHOTOS_PER_ADD,
	message: string = ru.media.tooManyPhotos
): File[] {
	const fit = Math.max(0, room);
	if (files.length <= fit) return files;
	toast.show({ message });
	return files.slice(0, fit);
}

/**
 * What may be added to a draft: the room (`max` photos in all) and the moments when nothing may be
 * (`locked` says why). «Повторить» of a failed upload asks it again, as the file was only picked then.
 */
export interface DraftGuard {
	max: number;
	/** Shown when there is no room. */
	limitMessage: string;
	/** Why nothing may be added now; null when it may. */
	locked: () => string | null;
}

/** A deletion waiting for its toast to go: sent now, or given up. `of`: the instance it belongs to. */
interface WaitingDelete {
	of: object;
	/** Sends it (once); true when the file is gone, false when the server refused. */
	commit: (keepalive: boolean) => Promise<boolean>;
	drop: () => void;
}
/** Deletions waiting for their toast to go: the page being left sends them at once. */
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping, nothing renders it
const waiting = new Set<WaitingDelete>();
/** Deletions on their way, with the instance each belongs to. */
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping, nothing renders it
const sending = new Map<Promise<boolean>, object>();
if (typeof window !== 'undefined')
	window.addEventListener('pagehide', () => {
		for (const w of [...waiting]) void w.commit(true);
	});

/**
 * Sends the waiting deletions now (of one instance, or all) and waits for them and for those already on
 * their way; false when one of them was refused (its tile is back, a toast says why).
 */
async function settleDeletes(of?: object): Promise<boolean> {
	const mine = (owner: object) => of === undefined || owner === of;
	for (const w of [...waiting]) if (mine(w.of)) void w.commit(false);
	const runs = [...sending].filter(([, owner]) => mine(owner)).map(([run]) => run);
	return (await Promise.all(runs)).every(Boolean);
}

// Signing out sends the waiting deletions while the token is still there (`settleQueues`): the toast
// that offers «Отменить» is cleared with the session, and a deletion sent after it would have no token.
// A refused one keeps the user asking (the dialog of unsaved edits) instead of signing out at once.
trackQueue({
	unsaved: () => waiting.size > 0,
	flush: async () => (await settleDeletes()) && waiting.size === 0,
	discard: () => {
		for (const w of [...waiting]) w.drop();
	}
});

/** What an instance that was left says about itself: whose uploads these are. */
interface Detached {
	/** У клиента даже изображения остаются файлами без обработки. */
	client?: {
		active: () => boolean;
		release: () => void;
		retry: (file: File) => Promise<void>;
	};
	/** A message about the owner the user has left. */
	about: (text: string) => string;
	/** What was added, once the queue of a left instance is empty. */
	added: (what: string) => string;
}

function createMedia<K>(
	owner: K,
	api: MediaApi<K>,
	mobileTarget: Exclude<MobileTarget, { kind: 'login' }> | null,
	left?: Detached,
	guard?: DraftGuard
) {
	/** This instance among the deletions of the page. */
	const self = {};
	const client = left?.client;
	const expired = () => client !== undefined && !client.active();
	let attachments = $state.raw<Attachment[]>([]);
	let pending = $state.raw<PendingUpload[]>([]);
	let loading = $state(false);
	let error = $state<string | null>(null);
	/** Uploads wait for each other here. */
	let tail: Promise<unknown> = Promise.resolve();
	/** The list on its way: until it comes, the owner may have more than is shown. */
	let listing: Promise<void> = Promise.resolve();
	let seq = 0;
	/** The owner is no longer shown: uploads go on and tell about themselves by toasts. */
	let detached = false;
	let edits = 0;
	function releaseIfIdle() {
		if (client && detached && edits === 0 && !pending.length) client.release();
	}
	/** The owner is gone for good (another draft, cancelled): nothing goes to it any more. */
	let retired = false;
	let added = { photo: 0, file: 0 };
	/** Uploaded while the list was on its way: the list does not know them yet. */
	let arrived: Attachment[] = [];
	// Ожидающие удаления и уже удалённые снимки могут ещё прийти в ответе на старый запрос.
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- фильтр применяется при чтении списка
	const removed = new Set<number>();

	const photos = $derived(attachments.filter((a) => a.kind === 'photo'));
	const files = $derived(attachments.filter((a) => a.kind === 'file'));

	let listSeq = 0;
	function reload(): Promise<void> {
		const mine = ++listSeq;
		loading = true;
		arrived = [];
		const run = (async () => {
			try {
				const list = await api.list(owner);
				if (mine !== listSeq) return;
				attachments = [...list, ...arrived.filter((a) => !list.some((l) => l.id === a.id))].filter(
					(a) => !removed.has(a.id)
				);
				error = null;
			} catch (e) {
				if (mine === listSeq) error = errorMessage(e);
			} finally {
				if (mine === listSeq) loading = false;
			}
		})();
		listing = run;
		return run;
	}

	const about = (text: string) => (detached && left ? left.about(text) : text);

	function fail(file: File, e: unknown): void {
		if (e instanceof ApiError && e.code === 'network') {
			toast.show({
				message: about(ru.media.uploadOffline(file.name)),
				tone: 'danger',
				action: { label: ru.common.retry, run: () => retry(file) }
			});
			return;
		}
		const why = e instanceof ApiError ? (e.body?.fields[0]?.message ?? e.message) : '';
		toast.show({
			message: about(ru.media.uploadFailed(file.name, why || ru.api.failed)),
			tone: 'danger'
		});
	}

	/** «Повторить»: the file goes again if the owner still takes it, as when it was first picked. */
	function retry(file: File): Promise<void> {
		if (retired || expired()) return Promise.resolve();
		if (client && detached) return client.retry(file);
		const why = guard?.locked();
		if (why) {
			toast.show({ message: why });
			return Promise.resolve();
		}
		if (guard) {
			const here = attachments.filter((a) => a.kind === 'photo').length;
			const coming = pending.filter((p) => p.photo).length;
			if (file.type.startsWith('image/') && here + coming >= guard.max) {
				toast.show({ message: guard.limitMessage });
				return Promise.resolve();
			}
		}
		return add([file]);
	}

	async function send(file: File, tile: PendingUpload): Promise<void> {
		try {
			const saved = await api.upload(owner, file);
			if (expired()) return;
			if (loading) arrived.push(saved);
			attachments = attachments.some((a) => a.id === saved.id)
				? attachments
				: [...attachments, saved];
			added[saved.kind] += 1;
		} catch (e) {
			if (!expired()) fail(file, e);
		} finally {
			pending = pending.filter((p) => p.id !== tile.id);
			if (detached && pending.length === 0 && !expired()) report();
			releaseIfIdle();
		}
	}

	/** Once the queue of a detached instance is empty: what was added, in one toast. */
	function report(): void {
		const parts = [
			added.photo > 0 ? countLabel(added.photo, ru.media.photoForms) : '',
			added.file > 0 ? countLabel(added.file, ru.media.fileForms) : ''
		].filter((x) => x !== '');
		added = { photo: 0, file: 0 };
		if (parts.length > 0 && left) toast.show({ message: left.added(parts.join(', ')) });
	}

	/** The order is left (another one opened, the panel or card closed). */
	function detach(): void {
		detached = true;
		if (pending.length === 0) added = { photo: 0, file: 0 };
		releaseIfIdle();
	}

	/** The owner is left for good: late retries do nothing. */
	function retire(): void {
		retired = true;
	}

	/** Resolves once the list and the uploads queued so far are done or have failed. */
	function idle(): Promise<void> {
		return Promise.all([listing, tail]).then(() => {});
	}

	/**
	 * The files that there is room for under the guard's limit (the photos there and on their way count);
	 * the rest are skipped with a toast. Files that are not pictures are not counted.
	 */
	function fitting(list: File[]): File[] {
		if (!guard) return list;
		let room =
			guard.max -
			attachments.filter((a) => a.kind === 'photo').length -
			pending.filter((p) => p.photo).length;
		const fit = list.filter((f) => !f.type.startsWith('image/') || room-- > 0);
		if (fit.length < list.length) toast.show({ message: guard.limitMessage });
		return fit;
	}

	/** Uploads the files one by one; resolves when all of them are done or have failed. */
	function add(files: File[]): Promise<void> {
		const list = fitting(files);
		if (list.length === 0) return Promise.resolve();
		const batch = list.map((file) => ({
			file,
			tile: {
				id: `up-${++seq}`,
				name: file.name,
				photo: !client && file.type.startsWith('image/')
			}
		}));
		pending = [...pending, ...batch.map((b) => b.tile)];
		const run = tail.then(async () => {
			// Пока загружался список, на сервере могли уже быть фотографии.
			// Плитки сразу видны в очереди, но свободные места проверяем перед отправкой.
			let notified = false;
			for (const { file, tile } of batch) {
				if (expired()) {
					pending = [];
					return;
				}
				if (guard && tile.photo) {
					while (loading) await listing;
					if (error || photos.length >= guard.max) {
						pending = pending.filter((p) => p.id !== tile.id);
						if (!notified)
							toast.show({ message: error ? ru.media.loadFailed : guard.limitMessage });
						notified = true;
						continue;
					}
				}
				await send(file, tile);
			}
		});
		tail = run;
		return run;
	}

	async function caption(id: number, text: string): Promise<boolean> {
		const before = attachments.find((a) => a.id === id);
		if (!before || expired()) return false;
		edits++;
		attachments = attachments.map((a) => (a.id === id ? { ...a, caption: text } : a));
		try {
			const saved = await api.caption(id, text);
			attachments = attachments.map((a) => (a.id === id ? saved : a));
			return true;
		} catch (e) {
			attachments = attachments.map((a) => (a.id === id ? before : a));
			if (!expired()) toast.show({ message: errorMessage(e), tone: 'danger' });
			return false;
		} finally {
			edits--;
			releaseIfIdle();
		}
	}

	/**
	 * The tile goes at once; «Фото удалено · Отменить» for 6 s. The request goes when the toast is gone
	 * (or the page is left, with `keepalive`); «Отменить» puts the tile back without any request.
	 */
	function remove(id: number): Promise<void> {
		const index = attachments.findIndex((a) => a.id === id);
		const before = attachments[index];
		if (!before || expired()) return Promise.resolve();
		edits++;
		const complete = () => {
			edits--;
			releaseIfIdle();
		};
		removed.add(id);
		attachments = attachments.filter((a) => a.id !== id);
		let settled = false;
		const restore = () => {
			removed.delete(id);
			if (attachments.some((a) => a.id === id)) return;
			const at = Math.min(index, attachments.length);
			attachments = [...attachments.slice(0, at), before, ...attachments.slice(at)];
		};
		const send = async (keepalive: boolean): Promise<boolean> => {
			try {
				await (keepalive ? api.remove(id, true) : api.remove(id));
				return true;
			} catch (e) {
				// Already gone is what was wanted.
				if (expired() || (e instanceof ApiError && e.status === 404)) return true;
				restore();
				toast.show({ message: about(errorMessage(e)), tone: 'danger' });
				return false;
			}
		};
		const commit = (keepalive: boolean): Promise<boolean> => {
			if (settled) return Promise.resolve(true);
			settled = true;
			waiting.delete(entry);
			// Sent before its toast went (accepting the intake, leaving): nothing is left to undo.
			forgetUndo();
			const run = send(keepalive);
			sending.set(run, self);
			void run.finally(() => {
				sending.delete(run);
				complete();
			});
			return run;
		};
		const entry: WaitingDelete = {
			of: self,
			commit,
			// Signing out without saving: the deletion is given up, the file stays on the server.
			drop: () => {
				settled = true;
				waiting.delete(entry);
				removed.delete(id);
				complete();
			}
		};
		waiting.add(entry);
		const forgetUndo = undo.push(
			about(before.kind === 'file' ? ru.media.fileDeleted : ru.media.photoDeleted),
			async () => {
				if (settled) return;
				settled = true;
				waiting.delete(entry);
				restore();
				complete();
			},
			// The button and Ctrl/⌘+Z dismiss the toast first and undo right after: the undo wins.
			() => queueMicrotask(() => void commit(false))
		);
		return Promise.resolve();
	}

	/**
	 * Sends this instance's deletions that wait for their toast now and waits for them (and for those
	 * already on their way): «Принять» of the intake hands the draft's photos to the order only after it.
	 * False when one was refused: its tile is back, and it goes with the order.
	 */
	function flushDeletes(): Promise<boolean> {
		return settleDeletes(self);
	}

	/** Список может запаздывать. Сервер прикрепит все снимки по ключу черновика. */
	async function prepareIntake(): Promise<boolean> {
		const [, deleted] = await Promise.all([tail, flushDeletes()]);
		return deleted;
	}

	void reload();

	return {
		mobileTarget,
		// Очередь клиента переживает компонент, а его $derived — нет.
		// У клиента все вложения хранятся как файлы, включая изображения.
		get photos() {
			return client ? [] : photos;
		},
		get files() {
			return client ? attachments : files;
		},
		get pending() {
			return pending;
		},
		get loading() {
			return loading;
		},
		get error() {
			return error;
		},
		add,
		idle,
		flushDeletes,
		prepareIntake,
		detach,
		resume() {
			detached = false;
			added = { photo: 0, file: 0 };
		},
		retire,
		caption,
		remove,
		reload
	};
}

export type Media = ReturnType<typeof createMedia>;
export type OrderMedia = Media;

// Закрытая карточка остаётся в памяти только до завершения очереди и возможной отмены удаления.
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- реестр очередей не участвует в отрисовке
const clientQueues = new Map<number, Media>();
onSessionReset(() => clientQueues.clear());

export function createClientMedia(clientId: number, api: MediaApi<number> = clientApi): Media {
	const current = clientQueues.get(clientId);
	if (current) {
		current.resume();
		return current;
	}
	const epoch = sessionEpoch();
	const media: Media = createMedia(clientId, api, null, {
		client: {
			active: () => epoch === sessionEpoch(),
			release: () => {
				if (clientQueues.get(clientId) === media) clientQueues.delete(clientId);
			},
			retry: (file) => {
				const queue = clientQueues.get(clientId);
				if (queue) return queue.add([file]);
				clientQueues.set(clientId, media);
				return media.add([file]);
			}
		},
		about: (text) => ru.media.ofClient(clientId, text),
		added: (what) => ru.media.addedToClient(clientId, what)
	});
	clientQueues.set(clientId, media);
	return media;
}

export function createOrderMedia(orderId: number, api: MediaApi<number> = orderApi): Media {
	return createMedia(
		orderId,
		api,
		{ kind: 'order', order_id: orderId },
		{
			about: (text) => ru.media.ofOrder(orderId, text),
			added: (what) => ru.media.addedToOrder(orderId, what)
		}
	);
}

/**
 * The photos of an intake draft, kept on the server under its key until the order is accepted. The sheet
 * keeps the instance while closed: uploads go on and show again at the next opening.
 */
export function createDraftMedia(
	key: string,
	api: MediaApi<string> = draftApi,
	guard?: DraftGuard
): Media {
	return createMedia(key, api, { kind: 'draft', draft_key: key }, undefined, guard);
}

/** The photos of a stock position: at most `MAX_STOCK_PHOTOS`, the server keeps the same limit. */
export function createStockMedia(
	itemId: number,
	api: MediaApi<number> = stockApi,
	guard: DraftGuard = {
		max: MAX_STOCK_PHOTOS,
		limitMessage: ru.stock.photoLimit,
		locked: () => null
	}
): Media {
	return createMedia(itemId, api, null, undefined, guard);
}
