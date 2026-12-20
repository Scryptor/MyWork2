import { sessionEpoch, settleQueues } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { isTauri } from '#lib/platform/tauri.js';
import {
	checkUpdate,
	downloadUpdate,
	installUpdate,
	prepareManualUpdate,
	updateProgress,
	updateStatus,
	type Release,
	type UpdateProgress,
	type UpdateStatus
} from '#lib/platform/updates.js';

const t = ru.updates;
const KEY = 'mw.updates';
const HOUR = 60 * 60 * 1000;
const DAY = 24 * HOUR;

interface Preferences {
	automatic: boolean;
	preview: boolean;
	current?: string;
	at?: number;
	release?: Release | null;
}

function read(): Preferences {
	const defaults = { automatic: true, preview: false };
	try {
		const p = JSON.parse(localStorage.getItem(KEY) ?? 'null') as Preferences | null;
		if (!p || typeof p.automatic !== 'boolean' || typeof p.preview !== 'boolean') return defaults;
		const r = p.release;
		if (
			r != null &&
			(typeof r.version !== 'string' ||
				typeof r.notes !== 'string' ||
				typeof r.url !== 'string' ||
				!(r.size === null || Number.isFinite(r.size)))
		) {
			return { automatic: p.automatic, preview: p.preview };
		}
		return p;
	} catch {
		return defaults;
	}
}

type Step = 'status' | 'check' | 'download' | 'install' | 'prepare';

/** Одна проверка и загрузка на рабочее место. Закрытие страницы настроек их не прерывает. */
export function createUpdates() {
	const prefs = read();
	let preview = $state(prefs.preview);
	let automatic = $state(prefs.automatic);
	let status = $state.raw<UpdateStatus | null>(null);
	let installed = $state.raw<Release | null>(null);
	let interrupted = $state<string | null>(null);
	let release = $state.raw<Release | null>(null);
	let progress = $state.raw<UpdateProgress | null>(null);
	let notice = $state<string | null>(null);
	let checked = $state(false);
	let ready = $state(false);
	let busy = $state<Step | null>(null);
	let error = $state<string | null>(null);
	let started = false;
	let cached = false;

	function persist() {
		try {
			localStorage.setItem(KEY, JSON.stringify(prefs));
		} catch {
			// Если локальное хранилище недоступно, выбор действует до закрытия окна.
		}
	}

	function setPreview(next: boolean) {
		if (busy || next === preview) return;
		prefs.preview = preview = next;
		delete prefs.at;
		delete prefs.release;
		release = null;
		notice = null;
		error = null;
		checked = ready = cached = false;
		persist();
	}

	function setAutomatic(next: boolean) {
		prefs.automatic = automatic = next;
		persist();
	}

	async function run<T>(step: Step, f: () => Promise<T>): Promise<T | undefined> {
		if (busy || !isTauri()) return;
		busy = step;
		if (step !== 'status') error = null;
		try {
			return await f();
		} catch (e) {
			error = e instanceof Error ? e.message : ru.platform.failed;
		} finally {
			busy = null;
		}
	}

	async function refresh() {
		const info = await updateStatus();
		if (!status) {
			installed = info.installed;
			interrupted = info.interrupted ?? null;
		}
		status = info;
		return info;
	}

	async function fetchRelease() {
		prefs.at = Date.now();
		prefs.current = status?.current;
		persist();
		const found = await checkUpdate(preview).catch((error: unknown) => {
			// После сбоя следующая фоновая попытка нужна через час, в том числе после перезапуска.
			prefs.at = Date.now() - DAY + HOUR;
			persist();
			throw error;
		});
		// Проверенные байты хранятся в оболочке до конца текущего запуска.
		// После перезапуска из хранилища можно взять только описание выпуска.
		if (found) {
			const { ready: verified, ...description } = found;
			release = description;
			ready = verified === true;
		} else {
			release = null;
			ready = false;
		}
		cached = false;
		checked = true;
		prefs.release = release;
		persist();
	}

	async function receive(version: string) {
		busy = 'download';
		let timer: ReturnType<typeof setTimeout> | undefined;
		let active = true;
		const poll = async () => {
			try {
				const p = await updateProgress();
				if (active) progress = p;
			} catch {
				// Ошибку скачивания и проверки подписи сообщает сама команда загрузки.
			}
			if (active) timer = setTimeout(() => void poll(), 500);
		};
		timer = setTimeout(() => void poll(), 500);
		try {
			await downloadUpdate(version);
			ready = true;
		} finally {
			active = false;
			clearTimeout(timer);
			progress = null;
		}
	}

	async function search(background: boolean) {
		busy = 'check';
		notice = null;
		const retryManually = background && interrupted !== null;
		await fetchRelease();
		if (!release || retryManually) return;
		if (background) notice = release.version;
		if (automatic && status && !status.manual && !ready) await receive(release.version);
	}

	async function start() {
		if (!isTauri() || started) return;
		started = true;
		await run('status', async () => {
			const info = await refresh();
			const elapsed = Date.now() - (prefs.at ?? 0);
			if (prefs.current === info.current && elapsed >= 0 && elapsed < DAY) {
				release = prefs.release ?? null;
				checked = prefs.release !== undefined;
				cached = release !== null;
				return;
			}
			await search(true);
		});
	}

	/** В открытой программе не подменяем предложение в момент подтверждения установки.
	 * Ручная проверка также отодвигает следующую фоновую на сутки. */
	function watch(blocked: () => boolean) {
		let timer: ReturnType<typeof setTimeout>;
		let active = isTauri();
		const schedule = () => {
			if (!active) return;
			const elapsed = Date.now() - (prefs.at ?? Date.now());
			const next = elapsed < 0 || elapsed >= DAY ? 60000 : DAY - elapsed;
			timer = setTimeout(() => void poll(), next);
		};
		const poll = async () => {
			const elapsed = Date.now() - (prefs.at ?? 0);
			if ((elapsed < 0 || elapsed >= DAY) && !busy && !blocked()) {
				await run('status', async () => {
					await refresh();
					await search(true);
				});
			}
			schedule();
		};
		if (active) void start().then(schedule);
		return () => {
			active = false;
			clearTimeout(timer);
		};
	}

	function check() {
		return run('check', async () => {
			await refresh();
			await search(false);
		});
	}

	function download() {
		return run('download', async () => {
			if (!release || !status || status.manual || ready) return;
			const { version } = release;
			// После перезапуска из локального хранилища можно показать заметки, но нельзя
			// использовать их для скачивания. Сначала оболочка заново найдёт этот выпуск.
			if (cached) {
				busy = 'check';
				await fetchRelease();
				if (release?.version !== version || ready) return;
			}
			await receive(version);
		});
	}

	async function beforeInstall(manage: boolean) {
		const epoch = sessionEpoch();
		const mode = status?.mode;
		const info = await refresh();
		if (info.mode !== mode) throw new Error(t.changed);
		if (mode !== 'client' && !manage) throw new Error(t.restricted);
		if (!(await settleQueues()) || epoch !== sessionEpoch()) throw new Error(t.unsaved);
		return mode;
	}

	function install(manage: boolean) {
		return run('install', async () => {
			if (!release || !ready || status?.manual) return;
			const mode = await beforeInstall(manage);
			if (status?.manual) throw new Error(status.manual);
			await installUpdate(release.version, mode);
			ready = false;
		});
	}

	function prepareManual(manage: boolean) {
		return run('prepare', async () => {
			const mode = await beforeInstall(manage);
			const path = await prepareManualUpdate(mode);
			if (mode !== 'client' && !path) throw new Error(t.backupFailed);
			return path;
		});
	}

	return {
		get status() {
			return status;
		},
		get preview() {
			return preview;
		},
		get automatic() {
			return automatic;
		},
		get installed() {
			return installed;
		},
		get interrupted() {
			return interrupted;
		},
		get release() {
			return release;
		},
		get notice() {
			return notice;
		},
		get progress() {
			return progress;
		},
		get busy() {
			return busy;
		},
		get ready() {
			return ready;
		},
		get checked() {
			return checked;
		},
		get error() {
			return error;
		},
		setAutomatic,
		setPreview,
		start,
		watch,
		check,
		download,
		install,
		prepareManual,
		dismissInstalled() {
			installed = null;
		},
		dismissInterrupted() {
			interrupted = null;
		},
		dismissNotice() {
			notice = null;
		},
		async open() {
			if (!started) return start();
			if (status) await run('status', refresh);
		}
	};
}

export const updates = createUpdates();
