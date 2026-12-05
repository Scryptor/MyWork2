import { expect, it, vi } from 'vitest';
import type { Assignment } from '$api/Assignment';
import { readAssignmentWindow } from './list.js';

const row = (id: number, version = 1): Assignment => ({
	id,
	version,
	title: 'Поручение',
	whole_team: true,
	assignees: [],
	author_id: 1,
	author_name: 'Игорь',
	due_at: null,
	urgent: false,
	steps: [],
	note: '',
	done: false,
	overdue: false,
	today: false,
	can_complete: true
});

it('при обновлении нескольких страниц оставляет одну актуальную карточку, если она сместилась между запросами', async () => {
	const fetchPage = vi
		.fn()
		.mockResolvedValueOnce({ items: Array.from({ length: 500 }, (_, i) => row(i + 1)), total: 600 })
		.mockResolvedValueOnce({
			items: [row(500, 2), ...Array.from({ length: 99 }, (_, i) => row(501 + i))],
			total: 600
		});
	const signal = new AbortController().signal;
	const result = await readAssignmentWindow({ scope: 'mine', limit: 600 }, signal, fetchPage);
	expect(fetchPage).toHaveBeenNthCalledWith(2, { scope: 'mine', offset: 500, limit: 100 }, signal);
	expect(result.items.filter((r) => r.id === 500).map((r) => r.version)).toEqual([2]);
	expect(result.items.length).toBe(599);
	expect(result.total).toBe(600);
});
