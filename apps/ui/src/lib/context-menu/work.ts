import type { Assignment } from '$api/Assignment';
import type { DictionaryKind } from '$api/DictionaryKind';
import type { LabelTemplate } from '$api/LabelTemplate';
import type { LabelJob } from '$api/LabelJob';
import { assignedTo } from '#lib/assignments/view.js';
import { formatFull } from '#lib/format/date.js';
import { jobActions, stage } from '#lib/labels/job.js';
import type { OrderFilters } from '#lib/orders/view.js';
import type { CatalogRow } from '#lib/settings/catalog-state.svelte.js';
import type { RowContext } from './types.js';

type Action = () => unknown;

interface AssignmentActions {
	open: Action;
	steps: Action;
	duplicate: Action;
	mark: Action;
	busy: boolean;
}
export function assignmentMenu(
	task: Assignment,
	{ open, steps, duplicate, mark, busy }: AssignmentActions
): RowContext {
	const simple = !task.steps.length && task.can_complete;
	return {
		section: 'assignments',
		conditions: [task.done ? 'done' : 'pending', ...(task.urgent ? ['urgent'] : [])],
		fields: {
			'поручение.тема': task.title,
			'поручение.исполнители': assignedTo(task),
			'поручение.автор': task.author_name,
			'поручение.срок': task.due_at ? formatFull(task.due_at) : '',
			'поручение.шаги': task.steps.map((step) => (step.done ? '✓ ' : '• ') + step.title).join('\n'),
			'поручение.заметка': task.note
		},
		commands: {
			open: { run: open },
			complete: simple && !task.done && { run: mark, disabled: busy },
			reopen: simple && task.done && { run: mark, disabled: busy },
			steps: task.steps.length > 0 && { run: steps },
			duplicate: { run: duplicate }
		}
	};
}

interface LabelActions {
	open: Action;
	duplicate: Action;
	rename: Action;
	print?: Action;
	remove: Action;
}
export function templateMenu(
	template: Pick<LabelTemplate, 'name' | 'shared'>,
	manage: boolean,
	actions: LabelActions
): RowContext {
	const edit = !template.shared || manage;
	return {
		section: 'templates',
		fields: { 'шаблон.название': template.name },
		commands: {
			open: { run: actions.open },
			duplicate: { run: actions.duplicate },
			rename: edit && { run: actions.rename },
			print: actions.print && { run: actions.print },
			remove: edit && { run: actions.remove, danger: true }
		}
	};
}

interface JobActions {
	repeat?: Action;
	cancel: Action;
	resume: Action;
	busy: boolean;
}
export function jobMenu(job: LabelJob, { repeat, resume, cancel, busy }: JobActions): RowContext {
	const allow = jobActions(job);
	return {
		section: 'jobs',
		conditions: job.mine ? ['mine'] : [],
		fields: {
			'печать.номер': String(job.id),
			'печать.принтер': job.printer_name,
			'печать.количество': String(job.count),
			'печать.статус': stage(job),
			'печать.ошибка': job.reason
		},
		commands: {
			repeat: allow.repeat && repeat && { run: repeat, disabled: busy },
			resume: allow.resume && { run: resume, disabled: busy },
			cancel: allow.cancel && { run: cancel, disabled: busy, danger: true }
		}
	};
}

export type CatalogKind = DictionaryKind | 'point' | 'status';
export function dictionaryFilter(kind: CatalogKind, row: CatalogRow): OrderFilters | null {
	switch (kind) {
		case 'brand':
			return { brand: row.label };
		case 'device_type':
			return { deviceType: row.label };
		case 'point':
			return { pointId: row.id };
		case 'status':
			return { statusIds: [row.id] };
		default:
			return null;
	}
}
interface DictionaryActions {
	edit: (row: CatalogRow) => unknown;
	archive: (id: number, archive: boolean) => unknown;
	duplicate?: (row: CatalogRow) => unknown;
	orders?: Action;
}
export function dictionaryMenu(
	row: CatalogRow,
	readonly: boolean,
	{ edit, archive, duplicate, orders }: DictionaryActions
): RowContext {
	return {
		section: 'dictionaries',
		fields: { 'справочник.значение': row.label },
		commands: {
			edit: !readonly && { run: () => edit(row) },
			duplicate: !readonly && duplicate && { run: () => duplicate(row) },
			orders: orders && row.count !== 0 && { run: orders },
			archive: !readonly && !row.archived && { run: () => archive(row.id, true) },
			restore: !readonly && row.archived && { run: () => archive(row.id, false) }
		}
	};
}
