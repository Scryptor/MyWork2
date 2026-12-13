import { ru } from '#lib/i18n/ru.js';

// Текст исключения может содержать путь или сообщение из SSH. Показываем только известные коды.
export function errorCode(error: unknown): keyof typeof ru.vps.errors {
	const code = error instanceof Error ? error.message : error;
	return typeof code === 'string' && Object.hasOwn(ru.vps.errors, code)
		? (code as keyof typeof ru.vps.errors)
		: 'unknown';
}

export function vpsError(error: unknown) {
	return ru.vps.errors[errorCode(error)];
}
