/** Закрытие журнала отменяет текущее чтение, таймер ограничивает только одну операцию. */
export async function withReadTimeout<T>(
	parent: AbortSignal,
	ms: number,
	read: (signal: AbortSignal) => Promise<T>
): Promise<T> {
	if (parent.aborted) throw new DOMException('Чтение отменено', 'AbortError');
	const controller = new AbortController();
	const abort = () => controller.abort();
	parent.addEventListener('abort', abort, { once: true });
	const timer = setTimeout(abort, ms);
	try {
		return await read(controller.signal);
	} finally {
		clearTimeout(timer);
		parent.removeEventListener('abort', abort);
	}
}
