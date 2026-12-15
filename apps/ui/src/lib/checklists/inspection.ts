import type { ChecklistItem } from '$api/ChecklistItem';
import { sameValue } from '#lib/orders/merge.js';
import { isPort, outlines, portName, samePortPosition, sides } from './positions.js';
import { parseLocalDateTime, dayNumber } from '#lib/format/date.js';
import type { Order } from '$api/Order';
import type { Checklist } from '$api/Checklist';
import type { ChecklistStamp } from '$api/ChecklistStamp';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import type { ChecklistPhoto } from '$api/ChecklistPhoto';
import type { ChecklistResult } from '$api/ChecklistResult';

export type Status = ChecklistResult['status'];
export const labels = {
	ok: 'Исправно',
	defect: 'Дефект',
	skipped: 'Пропущено',
	absent: 'Нет в модели'
} satisfies Record<Status, string>;
export const statuses = Object.keys(labels) as Status[];
export const blank = (template: ChecklistTemplate): Checklist => ({
	template,
	results: [],
	photos: [],
	note: ''
});

export function restartInspection(source: Checklist): Checklist {
	const next = blank(source.template);
	if (source.published_template_id) next.published_template_id = source.published_template_id;
	return next;
}

export function summary(sheet: Checklist) {
	const counts = {
		ok: 0,
		defect: 0,
		skipped: 0,
		absent: 0,
		pending: sheet.template.items.length - sheet.results.length
	};
	for (const r of sheet.results) counts[r.status]++;
	return { ...counts, checked: counts.ok + counts.defect };
}

export function mark(
	sheet: Checklist,
	key: string,
	status: Status | null,
	note?: string
): Checklist {
	const results = sheet.results.filter((r) => r.key !== key);
	if (status)
		results.push({
			key,
			status,
			note: note ?? sheet.results.find((r) => r.key === key)?.note ?? ''
		});
	return { ...sheet, results };
}

export function pendingItems(sheet: Checklist) {
	const answered = new Set(sheet.results.map((r) => r.key));
	return sheet.template.items.filter((item) => !answered.has(item.key));
}

export function pendingByGroup(sheet: Checklist) {
	const counts = new Map(sheet.template.items.map((item) => [item.group, 0]));
	for (const { group } of pendingItems(sheet)) counts.set(group, (counts.get(group) ?? 0) + 1);
	return counts;
}

export function sectionStatus(pending: number) {
	return pending ? 'Без отметки ' + pending : 'Всё отмечено';
}

export const commentLimit = 300;
// В API длина комментария считается по символам Unicode, как в Rust str::chars.
export const commentLength = (text: string) => Array.from(text).length;

export function skipPreview(note: string, reason: string) {
	const line = 'Причина пропуска — ' + reason.trim();
	const append = reason.trim() && !note.split(/\r?\n/).includes(line);
	const separator = note && !note.endsWith('\n') ? '\n' : '';
	const comment = append ? note + separator + line : note;
	return { comment, length: commentLength(comment) };
}

export function skipRemaining(sheet: Checklist, reason: string): Checklist {
	const pending = pendingItems(sheet);
	const { comment, length } = skipPreview(sheet.note, reason);
	if (!pending.length || !reason.trim() || length > commentLimit) return sheet;
	const extra = pending.map(({ key }): ChecklistResult => ({ key, status: 'skipped', note: '' }));
	return { ...sheet, results: [...sheet.results, ...extra], note: comment };
}

function sameItem(a: ChecklistItem, b: ChecklistItem, sameTemplate: boolean) {
	if (a.key !== b.key || a.group !== b.group || a.icon !== b.icon) return false;
	if (!isPort(a)) return a.label === b.label;
	if (!sameTemplate) return false;
	// Точное место меняется при перестановке, ключ остаётся у гнезда. Для старых форм
	// без координат сохраняем сопоставление по стороне и номеру.
	return a.position || b.position
		? portName(a) === portName(b)
		: a.label === b.label || samePortPosition(a, b);
}

export function previousResult(
	previous: Checklist | null | undefined,
	item: ChecklistItem,
	templateId = previous?.template.id
) {
	if (!previous) return;
	// После смены формы на выдаче связь с опубликованной копией остаётся в приёме.
	const sameTemplate =
		previous.template.id === templateId || previous.published_template_id === templateId;
	if (previous.template.items.some((i) => sameItem(i, item, sameTemplate)))
		return previous.results.find((r) => r.key === item.key);
}

export function currentIntake(
	sheet: Checklist | null | undefined,
	stamp?: ChecklistStamp | null,
	received?: string
) {
	return olderThanIntake(stamp, received) ? null : sheet;
}

export function sameInspection(a: Checklist, b: Checklist) {
	return (
		sameValue(a.template, b.template) &&
		a.published_template_id === b.published_template_id &&
		a.note === b.note &&
		sameValue(a.photos, b.photos) &&
		a.results.length === b.results.length &&
		a.results.every((r) =>
			sameValue(
				r,
				b.results.find((other) => other.key === r.key)
			)
		)
	);
}

export type TemplateAction = 'local' | 'position' | 'library' | 'published';

export function changeTemplate(
	sheet: Checklist,
	template: ChecklistTemplate,
	action: TemplateAction | 'publishDraft' = 'local'
): Checklist {
	// Опубликованный из заказа шаблон имеет свой идентификатор в библиотеке.
	// Обе проверки должны сохранить общий исходный идентификатор для сравнения гнёзд.
	const linked = action === 'published' || template.id === sheet.published_template_id;
	const sameTemplate = linked || action === 'publishDraft' || sheet.template.id === template.id;
	const results = sheet.results.filter((r) =>
		template.items.some(
			(i) => i.key === r.key && sheet.template.items.some((old) => sameItem(old, i, sameTemplate))
		)
	);
	if (linked)
		return {
			...sheet,
			template: { ...template, id: sheet.template.id },
			published_template_id: template.id,
			results
		};
	const next = { ...sheet, template, results };
	if (!sameTemplate || action === 'library' || action === 'publishDraft')
		delete next.published_template_id;
	return next;
}

const text = (v: unknown) => typeof v === 'string' && v.trim() !== '';

function validPosition({ position }: ChecklistItem) {
	return (
		position === undefined ||
		(!!position &&
			sides.some((s) => s.key === position.side) &&
			Number.isInteger(position.offset) &&
			position.offset >= 0 &&
			position.offset <= 10000)
	);
}

export function readTemplate(raw: unknown): ChecklistTemplate | null {
	if (!raw || typeof raw !== 'object') return null;
	const t = raw as Partial<ChecklistTemplate>;
	if (
		!text(t.id) ||
		!text(t.name) ||
		(t.outline !== undefined && !Object.hasOwn(outlines, t.outline)) ||
		(t.other_devices !== undefined &&
			(!Array.isArray(t.other_devices) || (t.other_devices.length > 0 && !t.device))) ||
		![...(t.device === undefined ? [] : [t.device]), ...(t.other_devices ?? [])].every(
			(d) => d && [d.device_type, d.brand, d.model].every(text)
		) ||
		!Array.isArray(t.items) ||
		!t.items.length ||
		t.items.length > 48 ||
		!t.items.every((i) => i && [i.key, i.label, i.group, i.icon].every(text) && validPosition(i))
	)
		return null;
	if (new Set(t.items.map((i) => i.key)).size !== t.items.length) return null;
	return raw as ChecklistTemplate;
}

/** Черновик хранится между запусками. Поломанные данные не должны блокировать приём. */
export function readChecklist(raw: unknown): Checklist | null {
	if (!raw || typeof raw !== 'object') return null;
	const s = raw as Partial<Checklist>;
	const t = readTemplate(s.template);
	if (!t) return null;
	const keys = new Set(t.items.map((i) => i.key));
	if (
		typeof s.note !== 'string' ||
		(s.published_template_id !== undefined &&
			(!text(s.published_template_id) || Array.from(s.published_template_id).length > 64)) ||
		!Array.isArray(s.results) ||
		!s.results.every(
			(r) => r && keys.delete(r.key) && statuses.includes(r.status) && typeof r.note === 'string'
		)
	)
		return null;
	if (
		!Array.isArray(s.photos) ||
		s.photos.length > 12 ||
		!s.photos.every(
			(p) =>
				p &&
				Number.isSafeInteger(p.attachment_id) &&
				p.attachment_id > 0 &&
				text(p.description) &&
				[p.x, p.y, p.width, p.height].every(Number.isFinite) &&
				p.x >= 0 &&
				p.y >= 0 &&
				p.width > 0 &&
				p.height > 0 &&
				p.x + p.width <= 1 + 1e-9 &&
				p.y + p.height <= 1 + 1e-9
		)
	)
		return null;
	return raw as Checklist;
}

export type Corner = 'nw' | 'ne' | 'sw' | 'se';
const clamp = (v: number, min: number, max: number) => Math.max(min, Math.min(v, max));
export const whole = { x: 0, y: 0, width: 1, height: 1 };
export const moveCrop = (p: ChecklistPhoto, dx: number, dy: number): ChecklistPhoto => ({
	...p,
	x: clamp(p.x + dx, 0, 1 - p.width),
	y: clamp(p.y + dy, 0, 1 - p.height)
});
export function resizeCrop(
	p: ChecklistPhoto,
	dx: number,
	dy: number,
	corner: Corner
): ChecklistPhoto {
	const min = 0.08;
	const x = corner.endsWith('w') ? clamp(p.x + dx, 0, p.x + p.width - min) : p.x;
	const y = corner.startsWith('n') ? clamp(p.y + dy, 0, p.y + p.height - min) : p.y;
	const endX = corner.endsWith('e') ? clamp(p.x + p.width + dx, x + min, 1) : p.x + p.width;
	const endY = corner.startsWith('s') ? clamp(p.y + p.height + dy, y + min, 1) : p.y + p.height;
	return { ...p, x, y, width: endX - x, height: endY - y };
}
export function zoomCrop(p: ChecklistPhoto, zoom: number): ChecklistPhoto {
	const scale = 1 / (zoom * Math.max(p.width, p.height));
	const width = clamp(p.width * scale, 0.08, 1);
	const height = clamp(p.height * scale, 0.08, 1);
	return moveCrop({ ...p, width, height }, (p.width - width) / 2, (p.height - height) / 2);
}

export function olderThanIntake(stamp?: ChecklistStamp | null, intake?: string) {
	if (stamp?.previous_intake) return true;
	// Ранее сохранённые проверки могут содержать только время и имя мастера.
	const a = stamp && parseLocalDateTime(stamp.at);
	const b = intake && parseLocalDateTime(intake);
	if (!a || !b) return false;
	const seconds = (value: typeof a) =>
		((dayNumber(value) * 24 + value.hour) * 60 + value.minute) * 60 + value.second;
	return seconds(a) < seconds(b);
}

export class ChecklistConflict extends Error {
	constructor(readonly current: Order) {
		super('Чек-лист изменён на другом рабочем месте');
	}
}
