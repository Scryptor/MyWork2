/** Не сериализуем произвольные объекты ошибок или аргументы команд. */
export function clean(text: string) {
	const limited = text.slice(0, 16384);
	return (
		limited
			.replace(/(\/intake-drafts\/|attachments[/\\]drafts[/\\])[a-z0-9_%-]+/gi, '$1{key}')
			.replace(/MW1\.[^\s]*/gi, '[…]')
			.replace(
				/-----BEGIN [^-]*PRIVATE KEY-----[\s\S]*?(?:-----END [^-]*PRIVATE KEY-----|$)/gi,
				'[…]'
			)
			.replace(/(?:cookie|authorization|set-cookie)["']?\s*[:=][^\n]*/gi, '[…]')
			.replace(/(?:bearer|basic)\s+\S+/gi, '[…]')
			.replace(/(:\/\/)[^\s/]*@/g, '$1[…]@')
			.replace(
				/(?:password|passwd|passphrase|secret|token|private[_-]?key|ticket|invite|invitation|api[_-]?key|pin|пароль)["']?(?:\s*[:=]\s*|\s+(?!·))(?:"(?:\\.|[^"\\])*"|'[^']*'|[^\n·]*)/gi,
				'[…]'
			)
			.replace(/(?:code|код)["']?\s*[:=]?\s*["']?(?:\d{3}[-–]?\d{3}\b|[a-z0-9_-]{24,})/gi, '[…]')
			.replace(/((?:https?:\/\/|\/(?:capture|pair)\b)[^#\s]*)#[^\s]*/gi, '$1[…]')
			.replace(/\b\d{3}[-–]\d{3}\b/g, '[…]')
			.replace(/\r\n?/g, '\n') + (text.length > limited.length ? ' … [обрезано]' : '')
	);
}

export function causeText(error: unknown) {
	const parts: string[] = [];
	try {
		for (let i = 0; i < 5 && error != null; i++) {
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
	return clean(parts.join('\nПричина · ') || 'Причина недоступна');
}
