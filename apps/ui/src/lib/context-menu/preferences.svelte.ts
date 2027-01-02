import { ApiError } from '#lib/api/client.js';
import {
	getMenuPreferences,
	localStatusLinksSupported,
	putMenuPreferences
} from '#lib/api/context-menus.js';
import { onSessionReset } from '#lib/app/session-reset.js';
import { readStorage, writeStorage } from '#lib/design/storage.js';
import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
import { withMenuLock } from './local-lock.js';
import { defaultProfile, menuShortcutConflict, parseProfile, type MenuProfile } from './model.js';

export class LocalMenuConflict extends Error {
	constructor() {
		super('Меню изменены в другой вкладке на этом компьютере.');
	}
}

export function createPreferences() {
	let profile = $state.raw<MenuProfile>(defaultProfile());
	let loading = $state(false);
	let error = $state('');
	let unreadable = $state(false);
	let mode = $state<'local' | 'server' | 'legacy'>('local');
	let version = 0;
	let localVersion: string | null = null;
	let generation = 0;
	let task: AbortController | undefined;
	let key = '';
	function reset() {
		++generation;
		task?.abort();
		task = undefined;
		profile = defaultProfile();
		version = 0;
		localVersion = null;
		key = '';
		error = '';
		unreadable = false;
		loading = false;
		mode = 'local';
	}
	async function load(userId: number | null) {
		reset();
		const current = generation;
		loading = true;
		key = 'mw.contextMenus.v1.' + (userId ?? 'local');
		task = new AbortController();
		try {
			let raw = '';
			if (userId !== null) {
				try {
					const received = await getMenuPreferences(task.signal);
					if (current !== generation) return;
					mode = 'server';
					version = received.version;
					raw = received.document;
				} catch (e) {
					if (current !== generation) return;
					if (!(e instanceof ApiError) || ![404, 405].includes(e.status)) throw e;
					mode = 'legacy';
				}
			}
			if (mode !== 'server') {
				localVersion = readStorage(key);
				raw = localVersion ?? '';
			}
			// Если известна версия, можно предложить явную замену повреждённого профиля.
			// При сетевом сбое версия неизвестна, запись остаётся запрещена.
			if (raw) {
				try {
					profile = parseProfile(raw, false);
				} catch {
					unreadable = true;
				}
			}
		} catch {
			if (current === generation)
				error = 'Не удалось загрузить личные меню. Пока действуют стандартные команды.';
		} finally {
			if (current === generation) loading = false;
		}
	}
	async function save(next: MenuProfile, replaceUnreadable = false) {
		if (!key || loading || error) throw new Error('Сначала загрузите настройки меню.');
		if (unreadable && !replaceUnreadable) throw new Error('Подтвердите замену сохранённых меню.');
		const current = generation;
		const raw = JSON.stringify(next);
		const checked = parseProfile(raw);
		if (mode === 'server') {
			const saved = await putMenuPreferences({
				version,
				document: Object.keys(checked.sections).length ? raw : ''
			});
			if (current !== generation) return;
			version = saved.version;
		} else {
			const original = localVersion;
			await withMenuLock(key, () => {
				if (current !== generation) return;
				const latest = readStorage(key);
				if (latest === raw) return;
				if (latest !== original) throw new LocalMenuConflict();
				writeStorage(key, raw);
				if (readStorage(key) !== raw)
					throw new Error('Не удалось сохранить меню на этом компьютере.');
			});
			if (current !== generation) return;
			localVersion = raw;
		}
		profile = checked;
		unreadable = false;
	}
	return {
		get profile() {
			return profile;
		},
		get loading() {
			return loading;
		},
		get mode() {
			return mode;
		},
		get error() {
			return error;
		},
		get unreadable() {
			return unreadable;
		},
		load,
		save,
		reset
	};
}
export const menuPreferences = createPreferences();

// Ссылка и личные меню появились в одной версии сервера. В режиме без входа
// проверяем наличие ссылки один раз при включённой публикации статуса.
let localLinks = $state(false);
export function watchLocalStatusLinks() {
	const controller = new AbortController();
	const { signal } = controller;
	void localStatusLinksSupported(signal)
		.then((supported) => {
			if (!signal.aborted) localLinks = supported;
		})
		.catch(() => {
			if (!signal.aborted) localLinks = false;
		});
	return () => {
		controller.abort();
		localLinks = false;
	};
}
export function statusLinksSupported() {
	return menuPreferences.mode === 'server' || (menuPreferences.mode === 'local' && localLinks);
}

workspaceKeys.setMenuCheck((spec) => {
	if (menuPreferences.loading) return { message: 'Дождитесь загрузки личных меню.' };
	if (menuPreferences.error || menuPreferences.unreadable)
		return { message: 'Сначала загрузите контекстные меню, чтобы проверить сочетания клавиш.' };
	return menuShortcutConflict(menuPreferences.profile, spec);
});
onSessionReset(menuPreferences.reset);
