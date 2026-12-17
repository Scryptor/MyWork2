import type { SupportQuery } from '$api/SupportQuery';
import type { SupportReport } from '$api/SupportReport';
import { request, ApiError } from '#lib/api/client.js';
import { clean } from './sanitize.js';
import type { Entry } from './journal.js';

export async function serverDetails(selected: Entry[], signal: AbortSignal) {
	const ids = [
		...new Set(selected.flatMap((e) => (e.failed && e.requestId ? [e.requestId] : [])))
	].reverse();
	const messages = new Map<string, string[]>();
	const notices: string[] = [];
	if (ids.length > 500) notices.push('Подробности запрошены только для последних 500 отказов.');
	try {
		for (let i = 0; i < Math.min(ids.length, 500); i += 100) {
			if (signal.aborted) break;
			const body: SupportQuery = { request_ids: ids.slice(i, i + 100) };
			const result = await request<SupportReport>('POST', '/support/diagnostics', {
				body,
				signal,
				quietUnauthenticated: true
			});
			if (!Array.isArray(result?.entries)) throw new Error();
			for (const row of result.entries) {
				if (!body.request_ids.includes(row.request_id)) continue;
				const parts = messages.get(row.request_id) ?? [];
				parts.push('Сервер · ' + new Date(row.at_ms).toISOString() + ' · ' + clean(row.message));
				messages.set(row.request_id, parts);
			}
		}
		if (messages.size < Math.min(ids.length, 500))
			notices.push('По части запросов у сервера нет сведений.');
	} catch (error) {
		messages.clear();
		const status = error instanceof ApiError ? error.status : 0;
		notices.push(
			status === 403 || status === 401
				? 'Нет доступа к подробностям сервера.'
				: status === 404 || status === 405
					? 'Сервер не поддерживает выгрузку подробностей.'
					: 'Подробности сервера недоступны.'
		);
	}
	return { messages, notices };
}
