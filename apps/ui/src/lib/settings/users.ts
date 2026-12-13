import type { User } from '$api/User';
import { ApiError, errorMessage } from '#lib/api/client.js';
import { normalizeSearch } from '#lib/format/search.js';
import { ru } from '#lib/i18n/ru.js';

/** What the server found wrong in each field of a 422, in its own words (`last_admin`, `duplicate`, …). */
export function userFieldErrors(e: unknown): Record<string, string> {
	if (!(e instanceof ApiError) || e.code !== 'validation') return {};
	return Object.fromEntries((e.body?.fields ?? []).map((f) => [f.field, f.message || e.message]));
}

/** The name of a user as lists show it: the display name, else the login. */
export const userTitle = (u: Pick<User, 'display_name' | 'login'>) =>
	u.display_name || u.login || ru.users.editTitle;

/** У тёзок показываем номера даже после фильтрации, чтобы не спутать записи при объединении. */
export function userListTitles(users: readonly User[]): Map<number, string> {
	const counts = new Map<string, number>();
	for (const u of users) {
		const key = normalizeSearch(userTitle(u));
		counts.set(key, (counts.get(key) ?? 0) + 1);
	}
	return new Map(
		users.map((u) => {
			const title = userTitle(u);
			return [u.id, counts.get(normalizeSearch(title)) === 1 ? title : `${title} № ${u.id}`];
		})
	);
}

/** The failure as a text: field messages together, or the general text. */
export function userFailure(e: unknown): string {
	const fields = Object.values(userFieldErrors(e));
	return fields.length > 0 ? fields.join('; ') : errorMessage(e);
}

/** Логин и состояние входа. Логин, показанный вместо имени, не дублируем. */
export function signInLine(
	u: Pick<User, 'login' | 'can_sign_in' | 'has_password'> &
		Partial<Pick<User, 'active' | 'display_name'>>
): string {
	const state =
		u.active === false
			? ru.users.disabled
			: !u.can_sign_in
				? ru.users.noSignIn
				: !u.has_password
					? ru.users.noPassword
					: '';
	if (!u.login || u.display_name === '' || u.login === u.display_name)
		return state || ru.users.signInAllowed;
	return state ? `${u.login} · ${state}` : u.login;
}
