import type { SupportQuery } from '$api/SupportQuery';
import type { SupportReport } from '$api/SupportReport';
import { request, ApiError } from '#lib/api/client.js';
import type { Entry } from './journal.js';
import { withReadTimeout } from './read-timeout.js';

export async function serverDetails(selected: Entry[], signal: AbortSignal) {
	const ids = [
		...new Set(selected.flatMap((e) => (e.failed && e.requestId ? [e.requestId] : [])))
	].reverse();
	const messages = new Map<string, string[]>();
	const notices: string[] = [];
	let denied = false;
	try {
		for (let i = 0; i < ids.length; i += 100) {
			if (signal.aborted) break;
			const body: SupportQuery = { request_ids: ids.slice(i, i + 100) };
			const result = await withReadTimeout(signal, 4500, (batch) =>
				request<SupportReport>('POST', '/support/diagnostics', {
					body,
					signal: batch,
					quietUnauthenticated: true
				})
			);
			if (!Array.isArray(result?.entries)) throw new Error();
			for (const row of result.entries) {
				if (!body.request_ids.includes(row.request_id)) continue;
				const parts = messages.get(row.request_id) ?? [];
				parts.push('Сервер · ' + new Date(row.at_ms).toISOString() + ' · ' + row.message);
				messages.set(row.request_id, parts);
			}
		}
		if (messages.size < ids.length) notices.push('По части запросов у сервера нет сведений.');
	} catch (error) {
		const status = error instanceof ApiError ? error.status : 0;
		denied = status === 403 || status === 401;
		if (denied || signal.aborted) messages.clear();
		notices.push(
			denied
				? 'Нет доступа к подробностям сервера.'
				: status === 404 || status === 405
					? 'Сервер не поддерживает выгрузку подробностей.'
					: 'Подробности сервера недоступны.'
		);
	}
	return { messages, notices, denied };
}
