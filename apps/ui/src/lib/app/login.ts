const HOME = '/orders';

/**
 * Возвращаемся только на страницу программы. После удаления сегментов пути
 * браузером адрес снова должен оставаться локальным при переходе по нему.
 */
export function safeNext(raw: string | null, origin: string): string {
	if (!raw || !raw.startsWith('/') || raw.startsWith('//') || raw.startsWith('/\\')) return HOME;
	let url: URL;
	try {
		url = new URL(raw, origin);
	} catch {
		return HOME;
	}
	if (url.origin !== origin || url.pathname.startsWith('//')) return HOME;
	if (url.pathname === '/login' || url.pathname === '/') return HOME;
	return url.pathname + url.search + url.hash;
}

/** The login page that brings the user back to `path` (pathname with the query). */
export function loginPath(path: string): '/login' | `/login?next=${string}` {
	return path === '/' || path.startsWith('/login')
		? '/login'
		: `/login?next=${encodeURIComponent(path)}`;
}

/**
 * The address is the sign-in page: the session ended (expired, signed out, new password). Guards of
 * unsaved edits let such a navigation through — without a session nothing can be saved anyway.
 */
export function isSignIn(url: URL): boolean {
	return url.pathname === '/login';
}

const SAVED_LOGINS = 'mw.logins';

/** История имён на этом устройстве не зависит от сохранения сеанса. */
export function savedLogins(): string[] {
	try {
		const stored: unknown = JSON.parse(localStorage.getItem(SAVED_LOGINS) ?? '[]');
		return Array.isArray(stored)
			? [...new Set(stored.filter((v): v is string => typeof v === 'string' && v.trim() !== ''))]
			: [];
	} catch {
		return [];
	}
}

/** Сохраняем только каноническое имя из ответа сервера после успешного входа. */
export function saveLogin(login: string): void {
	try {
		localStorage.setItem(
			SAVED_LOGINS,
			JSON.stringify([login, ...savedLogins().filter((v) => v !== login)])
		);
	} catch {
		// Вход доступен и в браузере с отключённым локальным хранилищем.
	}
}
