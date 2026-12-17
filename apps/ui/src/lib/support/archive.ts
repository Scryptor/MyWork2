import { getToken } from '#lib/api/session.js';
import { isTauri } from '#lib/platform/tauri.js';
import {
	connectJournal,
	supportDatabase,
	currentSupport,
	onSupportReset,
	snapshot,
	storageFailed,
	type Entry,
	type Snapshot
} from './journal.js';
import { clean } from './sanitize.js';

const key = 'mw.support.v2';
interface Archive {
	entries: Entry[];
	notice: string | null;
	os: string;
	version: string;
	run: string;
}

function valid(e: Entry) {
	return (
		e &&
		typeof e.id === 'string' &&
		typeof e.operation === 'string' &&
		Number.isSafeInteger(e.at) &&
		typeof e.message === 'string' &&
		['api', 'app', 'phone', 'network', 'vps'].includes(e.section)
	);
}
export function publicPhonePage() {
	return /^\/(capture|pair)(?:\/|$)/.test(location.pathname);
}
function scope() {
	if (publicPhonePage()) return null;
	if (!getToken()) return 'public';
	const storage = sessionStorage.getItem('mw.session') ? sessionStorage : localStorage;
	const session = JSON.parse(storage.getItem('mw.session') ?? 'null');
	if (!session || session.token !== getToken()) return null;
	const marker = storage.getItem('mw.support.session');
	return marker && marker + ':' + session.user_id;
}

export function startJournal() {
	if (isTauri()) {
		// В одной серии опросов сохраняем первый ответ, затем не чаще раза в
		// полминуты и перед сменой результата. Отказы уходят сразу.
		let previous: string | undefined;
		let pending: Entry | undefined;
		let timer: ReturnType<typeof setTimeout> | undefined;
		function clear() {
			clearTimeout(timer);
			timer = undefined;
			pending = undefined;
			previous = undefined;
		}
		function save(entries: Entry[]) {
			const database = supportDatabase();
			const current = currentSupport();
			void import('@tauri-apps/api/core')
				.then(({ invoke }) => {
					if (current()) return invoke('support_append', { entries, database });
				})
				.catch((error: unknown) => {
					if (current()) storageFailed(error);
				});
		}
		function flush() {
			if (pending) save([pending]);
			clearTimeout(timer);
			timer = undefined;
			pending = undefined;
		}
		connectJournal([], (entry) => {
			if (!entry.failed && entry.id === previous) {
				pending = entry;
				timer ??= setTimeout(flush, 30000);
				return;
			}
			save(pending ? [pending, entry] : [entry]);
			clear();
			previous = entry.id;
		});
		onSupportReset(clear);
		window.addEventListener('pagehide', flush);
		return;
	}
	let restore: Entry[] = [];
	let restoredDatabase: unknown;
	try {
		const raw = sessionStorage.getItem(key);
		if (raw) {
			const saved = JSON.parse(raw);
			if (saved.scope && saved.scope === scope() && Array.isArray(saved.entries)) {
				restoredDatabase = saved.database;
				const original: Entry[] = saved.entries.filter(valid);
				restore = original.map((e) => ({ ...e, message: clean(e.message) }));
				if (restore.some((e, i) => e.message !== original[i]?.message))
					sessionStorage.setItem(key, JSON.stringify({ ...saved, entries: restore }));
				if (saved.incomplete) storageFailed();
			} else sessionStorage.removeItem(key);
		}
	} catch {
		storageFailed();
	}
	let timer: ReturnType<typeof setTimeout> | undefined;
	function flush() {
		clearTimeout(timer);
		timer = undefined;
		try {
			const owner = scope();
			if (!owner) {
				sessionStorage.removeItem(key);
				return;
			}
			const data = snapshot();
			const entries = data.entries.slice();
			while (entries.length) {
				try {
					sessionStorage.setItem(
						key,
						JSON.stringify({
							scope: owner,
							database: supportDatabase(),
							entries,
							incomplete: entries.length !== data.entries.length || data.notices.length > 0
						})
					);
					return;
				} catch {
					storageFailed();
					entries.splice(0, Math.ceil(entries.length / 2));
				}
			}
			sessionStorage.removeItem(key);
		} catch {
			storageFailed();
		}
	}
	connectJournal(
		restore,
		() => {
			timer ??= setTimeout(flush, 250);
		},
		restoredDatabase
	);
	window.addEventListener('pagehide', () => {
		if (timer !== undefined) flush();
	});
	onSupportReset(() => {
		clearTimeout(timer);
		timer = undefined;
		try {
			sessionStorage.removeItem(key);
		} catch {
			storageFailed();
		}
	});
}

export async function desktopHistory(data: Snapshot, signal: AbortSignal) {
	const { invoke } = await import('@tauri-apps/api/core');
	if (signal.aborted) return;
	const { entries, notice, version, os, run } = await invoke<Archive>('support_read', {
		token: getToken()
	});
	if (signal.aborted) return;
	const merged = new Map<string, Entry>();
	for (const item of entries.filter(valid))
		if (data.at - item.at <= 604800000)
			merged.set(item.id, { ...item, message: clean(item.message) });
	for (const item of data.entries) merged.set(item.id, item);
	data.entries = [...merged.values()].sort((a, b) => a.at - b.at);
	data.nativeRun = run;
	data.notices.push(clean('Клиент ' + version + ' · ' + os));
	if (notice) data.notices.push(clean(notice));
}
