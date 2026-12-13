import { ApiError, currentSessionToken } from '#lib/api/client.js';
import { sessionEpoch } from '#lib/app/session-reset.js';

/** Ответ потерян или прерван. Ошибки прав, конфликт и неверные данные сюда не попадают. */
export function uncertainWrite(e: unknown): boolean {
	return !(e instanceof ApiError) || !e.status || e.status === 408 || e.status >= 500;
}

/** Прежде чем продолжить запись после ожидания, сверяем экран и сеанс, в том числе в других вкладках. */
export function writeContext(current: () => boolean) {
	const epoch = sessionEpoch();
	const token = currentSessionToken();
	const started = performance.now();
	const active = () => epoch === sessionEpoch() && current() && currentSessionToken() === token;
	return {
		active,
		mayRetry: () => !!token && performance.now() - started <= 30_000 && active()
	};
}
