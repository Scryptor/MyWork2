import type { Assignment } from '$api/Assignment';
import type { AssignmentScope } from '$api/AssignmentScope';
import type { AssignmentPeriod } from '$api/AssignmentPeriod';
import { dayNumber, parseLocalDateTime, type LocalDateTime } from '#lib/format/date.js';

export interface AssignmentView {
	scope: AssignmentScope;
	period: AssignmentPeriod;
	urgent: boolean;
	assignment: number | null;
}

export function readAssignmentView(params: Pick<URLSearchParams, 'get'>): AssignmentView {
	const scope = params.get('scope');
	const period = params.get('period');
	const id = params.get('assignment') ?? '';
	return {
		scope: scope === 'all' || scope === 'given' ? scope : 'mine',
		period: period === 'today' || period === 'overdue' ? period : 'any',
		urgent: params.get('urgent') === '1',
		assignment: /^[1-9]\d*$/.test(id) && Number.isSafeInteger(Number(id)) ? Number(id) : null
	};
}

export function assignmentViewToSearch(view: AssignmentView): string {
	const p = new URLSearchParams();
	if (view.scope !== 'mine') p.set('scope', view.scope);
	if (view.period !== 'any') p.set('period', view.period);
	if (view.urgent) p.set('urgent', '1');
	if (view.assignment !== null) p.set('assignment', String(view.assignment));
	return p.toString();
}

export const assignedTo = (item: Assignment) =>
	item.whole_team ? 'Вся смена' : item.assignees.map((person) => person.name).join(', ');

const groupLabels = [
	'Просрочено',
	'Сегодня',
	'В ближайшие семь дней',
	'Позже',
	'Без срока',
	'Выполнены'
];

function groupIndex(item: Assignment, now: LocalDateTime): number {
	if (item.done) return 5;
	if (item.overdue) return 0;
	if (item.today) return 1;
	const deadline = item.due_at && parseLocalDateTime(item.due_at);
	if (!deadline) return 4;
	return dayNumber(deadline) - dayNumber(now) <= 7 ? 2 : 3;
}

export function assignmentGroups(items: Assignment[], now: LocalDateTime) {
	const groups = groupLabels.map((label) => ({ label, items: [] as Assignment[] }));
	for (const item of items) groups[groupIndex(item, now)]!.items.push(item);
	return groups.filter((group) => group.items.length > 0);
}
