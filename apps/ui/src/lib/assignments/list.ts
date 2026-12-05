import type { AssignmentListQuery } from '$api/AssignmentListQuery';
import type { AssignmentPage } from '$api/AssignmentPage';
import { listAssignments } from '#lib/api/assignments.js';
import { PAGE_SIZE } from '#lib/app/paged-list.svelte.js';

/** Перечитываем показанные строки порциями в пределах размера страницы API. */
export async function readAssignmentWindow(
	query: AssignmentListQuery,
	signal: AbortSignal,
	fetchPage = listAssignments
): Promise<AssignmentPage> {
	const count = query.limit ?? PAGE_SIZE;
	let offset = query.offset ?? 0;
	const end = offset + count;
	const first = await fetchPage({ ...query, limit: Math.min(count, 500) }, signal);
	offset += first.items.length;
	if (!first.items.length || offset >= Math.min(end, first.total)) return first;

	const byId = new Map(first.items.map((item) => [item.id, item]));
	let total = first.total;
	while (offset < Math.min(end, total)) {
		const next = await fetchPage({ ...query, offset, limit: Math.min(500, end - offset) }, signal);
		total = next.total;
		if (!next.items.length) break;
		// Закрытое поручение может переместиться на следующую страницу между запросами.
		for (const item of next.items) {
			const seen = byId.get(item.id);
			if (!seen || item.version >= seen.version) byId.set(item.id, item);
		}
		offset += next.items.length;
	}
	return { items: [...byId.values()], total };
}
