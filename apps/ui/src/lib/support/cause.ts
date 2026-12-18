export function causeText(error: unknown) {
	const parts: string[] = [];
	try {
		const seen = new Set<unknown>();
		while (error != null && !seen.has(error)) {
			seen.add(error);
			if (typeof error === 'string') {
				parts.push(error);
				break;
			}
			if (!(error instanceof Error || error instanceof DOMException)) {
				if (typeof error === 'object' && 'message' in error && typeof error.message === 'string')
					parts.push(error.message);
				break;
			}
			const stack = error.stack ?? '';
			parts.push(
				stack.includes(error.message) && stack
					? stack
					: [error.name + ': ' + error.message, stack].filter(Boolean).join('\n')
			);
			error = error.cause;
		}
	} catch {
		/* У чужого объекта может быть недоступен стек. */
	}
	return parts.join('\nПричина · ') || 'Причина недоступна';
}
