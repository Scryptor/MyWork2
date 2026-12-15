import type { ChecklistItem } from '$api/ChecklistItem';
import { sameValue } from '#lib/orders/merge.js';
import { samePortPosition } from './positions.js';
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

export function summary(sheet: Checklist) {
	const counts = {
		ok: 0,
		defect: 0,
		skipped: 0,
		absent: 0,
		pending: sheet.template.items.length - sheet.results.length
	};
	for (const r of sheet.results) counts[r.status]++;
	return counts;
}

export function mark(sheet: Checklist, key: string, status: Status | null, note = ''): Checklist {
	const results = sheet.results.filter((r) => r.key !== key);
	if (status) results.push({ key, status, note });
	return { ...sheet, results };
}

export function skipRemaining(sheet: Checklist, reason: string): Checklist {
	const pending = sheet.template.items.filter((i) => !sheet.results.some((r) => r.key === i.key));
	const extra = pending.map(({ key }): ChecklistResult => ({ key, status: 'skipped', note: '' }));
	return {
		...sheet,
		results: [...sheet.results, ...extra],
		note: [sheet.note.trim(), reason].filter(Boolean).join('\n')
	};
}

function sameItem(a: ChecklistItem, b: ChecklistItem) {
	return a.key === b.key && (a.label === b.label || samePortPosition(a, b));
}

export function previousResult(previous: Checklist | null | undefined, item: ChecklistItem) {
	if (previous?.template.items.some((i) => sameItem(i, item)))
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

export function changeTemplate(sheet: Checklist, template: ChecklistTemplate): Checklist {
	const results = sheet.results.filter((r) =>
		template.items.some(
			(i) => i.key === r.key && sheet.template.items.some((old) => sameItem(old, i))
		)
	);
	return { ...sheet, template, results };
}

const text = (v: unknown) => typeof v === 'string' && v.trim() !== '';

export function readTemplate(raw: unknown): ChecklistTemplate | null {
	if (!raw || typeof raw !== 'object') return null;
	const t = raw as Partial<ChecklistTemplate>;
	if (
		!text(t.id) ||
		!text(t.name) ||
		(t.device !== undefined &&
			(!t.device || ![t.device.device_type, t.device.brand, t.device.model].every(text))) ||
		!Array.isArray(t.items) ||
		!t.items.length ||
		t.items.length > 48 ||
		!t.items.every((i) => i && [i.key, i.label, i.group, i.icon].every(text))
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
		!Array.isArray(s.results) ||
		!s.results.every(
			(r) => r && keys.delete(r.key) && statuses.includes(r.status) && typeof r.note === 'string'
		)
	)
		return null;
	if (
		!Array.isArray(s.photos) ||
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
