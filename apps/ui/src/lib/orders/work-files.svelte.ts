import type { OrderFile } from '$api/OrderFile';
import {
	addOrderFile,
	createOrderFolder,
	deleteOrderFile,
	listOrderFiles
} from '#lib/api/attachments.js';
import { errorReason } from '#lib/api/client.js';
import { onSessionReset, sessionEpoch, trackQueue } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';

/** Панель, диалог и карточка одного заказа используют одну очередь даже при переходе между экранами. */
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- реестр не участвует в отрисовке
const folders = new Map<number, OrderFolder>();
onSessionReset(() => folders.clear());

export function openOrderFiles(orderId: number) {
	const folder = folders.get(orderId) ?? new OrderFolder(orderId);
	folders.set(orderId, folder);
	folder.attach();
	return folder;
}

interface Transfer {
	file: File;
	path: string;
	controller: AbortController;
}

export class OrderFolder {
	files = $state.raw<OrderFile[]>([]);
	pending = $state.raw<Transfer[]>([]);
	loading = $state(false);
	error = $state('');
	#epoch = sessionEpoch();
	#read = 0;
	#views = 0;
	#sending: Promise<void> | null = null;
	#untrack: () => void;

	constructor(readonly id: number) {
		this.#untrack = trackQueue({
			unsaved: () => this.pending.length > 0,
			flush: async () => {
				await this.#sending;
				return !this.pending.length;
			},
			discard: () => {
				for (const job of this.pending) job.controller.abort();
				this.pending = [];
			}
		});
	}

	attach() {
		if (!this.#views++) window.addEventListener('focus', this.reload);
		void this.reload();
	}

	detach() {
		if (!--this.#views) window.removeEventListener('focus', this.reload);
		this.#release();
	}

	#release() {
		if (this.#views || this.#sending) return;
		this.#untrack();
		if (folders.get(this.id) === this) folders.delete(this.id);
	}

	reload = async () => {
		const read = ++this.#read;
		this.loading = true;
		this.error = '';
		try {
			const files = await listOrderFiles(this.id);
			if (read === this.#read) this.files = files;
		} catch (e) {
			if (read === this.#read) this.error = errorReason(e);
		} finally {
			if (read === this.#read) this.loading = false;
		}
	};

	async create(name: string) {
		if (this.#epoch !== sessionEpoch()) return;
		const saved = await createOrderFolder(this.id, name);
		this.#read++;
		this.loading = false;
		this.files = [...this.files.filter((file) => file.name !== saved.name), saved];
	}

	async remove(name: string) {
		if (this.#epoch !== sessionEpoch()) return;
		try {
			await deleteOrderFile(this.id, name);
			this.files = this.files.filter((file) => file.name !== name);
		} catch (e) {
			if (this.#epoch === sessionEpoch()) toast.show({ message: errorReason(e), tone: 'danger' });
		}
		if (this.#epoch === sessionEpoch()) void this.reload();
	}

	add = (files: File[], path = '') => {
		if (!files.length || this.#epoch !== sessionEpoch()) return;
		this.pending = [
			...this.pending,
			...files.map((file) => ({ file, path, controller: new AbortController() }))
		];
		this.#sending ??= this.#send();
	};

	cancel(job: Transfer) {
		job.controller.abort();
		this.pending = this.pending.filter((item) => item !== job);
	}

	async #send() {
		while (this.pending[0] && this.#epoch === sessionEpoch()) {
			const job = this.pending[0];
			const { file, path, controller } = job;
			try {
				const saved = await addOrderFile(this.id, file, path, controller.signal);
				if (this.#epoch !== sessionEpoch()) break;
				this.files = [...this.files.filter((f) => f.name !== saved.name), saved];
				if (!this.#views) toast.show({ message: ru.media.addedToOrder(this.id, saved.name) });
			} catch (e) {
				if (!controller.signal.aborted && this.#epoch === sessionEpoch()) {
					toast.show({
						message: ru.media.ofOrder(this.id, ru.media.uploadFailed(file.name, errorReason(e))),
						tone: 'danger'
					});
				}
			}
			this.pending = this.pending.filter((item) => item !== job);
		}
		this.#sending = null;
		// В Проводнике могли одновременно переместить или добавить другие файлы.
		if (this.#views && this.#epoch === sessionEpoch()) void this.reload();
		this.#release();
	}
}
