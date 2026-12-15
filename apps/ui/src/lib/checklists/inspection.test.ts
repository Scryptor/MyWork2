import { expect, it } from 'vitest';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import {
	blank,
	mark,
	skipRemaining,
	changeTemplate,
	moveCrop,
	resizeCrop,
	zoomCrop,
	summary,
	readChecklist
} from './inspection.js';

const template: ChecklistTemplate = {
	id: 'a',
	name: 'Телефон',
	items: ['power', 'glass', 'sound'].map((key) => ({ key, label: key, icon: key, group: 'Осмотр' }))
};
it('новая проверка не содержит ложных отметок, массовый пропуск не меняет найденный дефект', () => {
	const sheet = blank(template);
	expect(summary(sheet)).toMatchObject({ pending: 3, ok: 0 });
	const broken = mark(sheet, 'glass', 'defect', 'Скол');
	const result = skipRemaining(broken, 'Не включается');
	expect(result.results.find((r) => r.key === 'glass')).toMatchObject({
		status: 'defect',
		note: 'Скол'
	});
	expect(result.note).toBe('Не включается');
	expect(summary(result)).toMatchObject({ defect: 1, skipped: 2, ok: 0, pending: 0 });
	expect(mark(broken, 'glass', null).results).toEqual([]);
	expect(sheet.results).toHaveLength(0);
});
it('при смене формы оставляет только совпадающие проверки, не переносит результат на переименованную', () => {
	const sheet = mark(mark(blank(template), 'glass', 'ok'), 'sound', 'absent');
	const changed = changeTemplate(sheet, {
		...template,
		items: template.items.map((i) => (i.key === 'glass' ? { ...i, label: 'Крышка' } : i))
	});
	expect(changed.results.map((r) => r.key)).toEqual(['sound']);
	expect(sheet.results).toHaveLength(2);
	expect(
		readChecklist({
			...sheet,
			template: { ...template, items: [...template.items, ...template.items] }
		})
	).toBeNull();
});
const photo = { attachment_id: 14, description: 'Скол', x: 0, y: 0, width: 1, height: 1 };
it('масштабирует вокруг центра, удерживает рамку в пределах снимка и сохраняет подпись', () => {
	const zoomed = zoomCrop(photo, 2);
	expect(zoomed).toEqual({ ...photo, x: 0.25, y: 0.25, width: 0.5, height: 0.5 });
	expect(moveCrop(zoomed, 3, -2)).toEqual({ ...zoomed, x: 0.5, y: 0 });
	expect(resizeCrop(zoomed, 1, -1, 'ne')).toMatchObject({
		x: 0.25,
		y: 0,
		width: 0.75,
		height: 0.75
	});
	const tiny = resizeCrop(zoomed, -1, -1, 'se');
	expect(tiny.width).toBeGreaterThan(0);
	expect(tiny.height).toBeGreaterThan(0);
});

it('отличает осмотр прошлого обращения от проверки при текущем приёме', async () => {
	const { olderThanIntake } = await import('./inspection.js');
	const stamp = { at: '2026-12-01T22:04:59', by: 'Мастер', previous_intake: false };
	expect(olderThanIntake(stamp, '2026-12-01T22:05:00')).toBe(true);
	expect(olderThanIntake(stamp, stamp.at)).toBe(false);
	expect(olderThanIntake({ ...stamp, previous_intake: true }, stamp.at)).toBe(true);
	expect(olderThanIntake(undefined, '2026-12-01T22:05:00')).toBe(false);
});

it('изменение числа портов сохраняет отметку первого слева, замена стороны сбрасывает её', () => {
	const port = { key: 'one', icon: 'usb-a', group: 'Разъёмы', label: 'USB-A · слева' };
	const sheet = mark(blank({ ...template, items: [port] }), port.key, 'defect', 'Люфт');
	const two = changeTemplate(sheet, {
		...template,
		items: [
			{ ...port, label: 'USB-A · слева 1' },
			{ ...port, key: 'two', label: 'USB-A · слева 2' }
		]
	});
	expect(two.results).toEqual(sheet.results);
	expect(
		changeTemplate(sheet, { ...template, items: [{ ...port, label: 'USB-A · справа' }] }).results
	).toEqual([]);
});

it('сравнение при выдаче исключает прошлое обращение, а повтор тех же отметок не меняет подпись', async () => {
	const { currentIntake, sameInspection } = await import('./inspection.js');
	const sheet = mark(mark(blank(template), 'glass', 'ok'), 'sound', 'absent');
	const stamp = { by: 'Мастер', at: '2026-12-15T08:30:00', previous_intake: false };
	expect(currentIntake(sheet, stamp, '2026-12-15T09:00:00')).toBeNull();
	expect(currentIntake(sheet, stamp, stamp.at)).toEqual(sheet);
	expect(sameInspection(sheet, { ...sheet, results: [...sheet.results].reverse() })).toBe(true);
	expect(sameInspection(sheet, { ...sheet, note: 'Повторно' })).toBe(false);
});
