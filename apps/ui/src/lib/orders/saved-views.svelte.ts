import { onSessionReset } from '#lib/app/session-reset.js';
import { readStorage, writeStorage } from '#lib/design/storage.js';
import { normalizeSearch } from '#lib/format/search.js';
import { parseSavedViews, savedViewSearch, type SavedView } from './view.js';

/** «Мои виды» of the orders list, kept on this device. */
export const SAVED_VIEWS_KEY = 'mw.views';

export function createSavedViews() {
	let lastStored = readStorage(SAVED_VIEWS_KEY);
	let list = $state.raw<SavedView[]>(parseSavedViews(lastStored));

	function syncFromStorage() {
		const raw = readStorage(SAVED_VIEWS_KEY);
		if (raw === lastStored) return;
		lastStored = raw;
		list = parseSavedViews(raw);
	}

	function commit(next: SavedView[]) {
		list = next;
		const raw = JSON.stringify(next);
		writeStorage(SAVED_VIEWS_KEY, raw);
		// При отказе записи продолжаем с изменениями в памяти.
		if (readStorage(SAVED_VIEWS_KEY) === raw) lastStored = raw;
	}

	return {
		syncFromStorage,
		/** Signed out: what the device keeps is read again, nothing of the session's own stays. */
		reset(): void {
			lastStored = readStorage(SAVED_VIEWS_KEY);
			list = parseSavedViews(lastStored);
		},
		get list(): SavedView[] {
			return list;
		},
		/** A view under a name; the same name (in any case) is replaced in its place. */
		add(name: string, search: string): void {
			const clean = name.trim();
			if (clean === '') return;
			syncFromStorage();
			const key = normalizeSearch(clean);
			const at = list.findIndex((v) => normalizeSearch(v.name) === key);
			const view = { name: clean, search: savedViewSearch(search) };
			commit(at < 0 ? [...list, view] : list.with(at, view));
		},
		remove(view: SavedView): void {
			syncFromStorage();
			const index = list.findIndex((v) => v.name === view.name && v.search === view.search);
			if (index >= 0) commit(list.toSpliced(index, 1));
		}
	};
}

export const savedViews = createSavedViews();

if (typeof window !== 'undefined')
	window.addEventListener('storage', (event) => {
		if (event.key !== SAVED_VIEWS_KEY && event.key !== null) return;
		if (event.storageArea && event.storageArea !== localStorage) return;
		savedViews.syncFromStorage();
	});

onSessionReset(() => savedViews.reset());
