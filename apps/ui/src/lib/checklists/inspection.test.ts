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
	previousResult,
	sameInspection,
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
	expect(result.note).toBe('Причина пропуска — Не включается');
	expect(summary(result)).toMatchObject({ defect: 1, skipped: 2, ok: 0, pending: 0 });
	expect(mark(broken, 'glass', null).results).toEqual([]);
	expect(sheet.results).toHaveLength(0);
});
it('пишет причину один раз на отдельной строке и сохраняет исходный текст при повторном пропуске', () => {
	const note = '  Наружный осмотр  ';
	const first = skipRemaining({ ...blank(template), note }, '  Нет питания  ');
	expect(first.note).toBe(note + '\nПричина пропуска — Нет питания');
	const next = mark({ ...first, note: first.note + '\nОпломбировано' }, 'power', null);
	const repeated = skipRemaining(next, 'Нет питания');
	expect(repeated.note).toBe(next.note);
	expect(repeated.results).toHaveLength(3);
	expect(skipRemaining(repeated, 'Другая причина')).toEqual(repeated);
});
it('не создаёт пропуски без причины или за пределами 300 знаков с учётом перевода строки', () => {
	const sheet = { ...blank(template), note: '🔌'.repeat(277) };
	expect(skipRemaining(sheet, '  ')).toEqual(sheet);
	expect(skipRemaining(sheet, 'Тест')).toEqual(sheet);
	expect(skipRemaining(sheet, 'Нет').note).toBe(sheet.note + '\nПричина пропуска — Нет');
	expect(skipRemaining({ ...sheet, note: sheet.note + '\n' }, 'Нет').note).toBe(
		sheet.note + '\nПричина пропуска — Нет'
	);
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

const port = { key: 'first', icon: 'usb-c', group: 'Разъёмы', label: 'USB-C · слева 1' };
const moved = {
	...port,
	label: 'USB-C · справа 2',
	position: { side: 'right' as const, offset: 5700 }
};
const intake = mark(blank({ ...template, items: [port] }), port.key, 'defect', 'Пропадает контакт');

it('после переноса на другую сторону с перенумерацией результат остаётся у того же гнезда', () => {
	expect(previousResult(intake, moved)?.note).toBe('Пропадает контакт');
	expect(changeTemplate(intake, { ...template, items: [moved] }).results).toEqual(intake.results);
	expect(previousResult(intake, { ...moved, key: 'other' })).toBeUndefined();
});

it('после уточнения места в приёме выдача без координат всё ещё относится к тому же гнезду', () => {
	const corrected = { ...intake, template: { ...template, items: [moved] } };
	expect(previousResult(corrected, port, template.id)?.note).toBe('Пропадает контакт');
	expect(previousResult(corrected, { ...port, label: 'USB-C' }, template.id)?.note).toBe(
		'Пропадает контакт'
	);
	expect(previousResult(corrected, port, 'другая форма')).toBeUndefined();
	expect(previousResult(corrected, { ...port, key: 'other' }, template.id)).toBeUndefined();
	expect(changeTemplate(corrected, intake.template).results).toEqual(intake.results);
});

it('уточнение места одного гнезда сохраняет ответ и комментарий при смене статуса', () => {
	const simple = { ...intake, template: { ...template, items: [{ ...port, label: 'USB-C' }] } };
	const positioned = changeTemplate(simple, { ...template, items: [moved] });
	expect(positioned.results).toEqual(intake.results);
	expect(mark(positioned, port.key, 'ok').results).toEqual([
		{ key: 'first', status: 'ok', note: 'Пропадает контакт' }
	]);
});

it.each([
	{ ...port, icon: 'usb-a' },
	{ ...port, group: 'Док-станция' },
	{ ...moved, label: 'Питание · справа 2' }
])(
	'замена гнезда с прежним ключом не переносит результат при изменении $icon, $group или $label',
	(replacement) => {
		expect(previousResult(intake, replacement)).toBeUndefined();
		expect(changeTemplate(intake, { ...template, items: [replacement] }).results).toEqual([]);
	}
);

it('при смене формы совпадения ключа и номера не хватает для переноса дефекта и ссылки на копию', () => {
	const published = { ...intake, published_template_id: 'copy' };
	expect(readChecklist(published)).toEqual(published);
	expect(mark(published, port.key, 'ok').published_template_id).toBe('copy');
	const next = changeTemplate(published, { ...published.template, id: 'other' });
	expect(next.results).toEqual([]);
	expect(next.published_template_id).toBeUndefined();
	expect(sameInspection(published, intake)).toBe(false);
});

it('выдача сопоставляет гнездо с опубликованной при приёме формой, но не с посторонней', () => {
	const published = { ...intake, published_template_id: 'copy' };
	expect(previousResult(published, moved, 'other')).toBeUndefined();
	expect(previousResult(published, { ...moved, key: 'other' }, 'copy')).toBeUndefined();
	expect(previousResult(published, moved, 'copy')?.note).toBe('Пропадает контакт');
});

it('при чтении черновика отклоняет недопустимые координаты, силуэт, назначения и идентификатор', () => {
	const custom = { ...template, outline: 'laptop', items: [moved] };
	const saved = { ...intake, template: custom };
	expect(readChecklist(saved)).toEqual(saved);
	for (const position of [
		{ side: 'unknown', offset: 10 },
		{ side: 'left', offset: -1 },
		{ side: 'left', offset: 10001 },
		{ side: 'back', offset: 0.1 }
	]) {
		expect(
			readChecklist({ ...intake, template: { ...custom, items: [{ ...port, position }] } })
		).toBeNull();
	}
	expect(readChecklist({ ...intake, template: { ...custom, outline: 'unknown' } })).toBeNull();
	expect(readChecklist({ ...intake, template: { ...custom, other_devices: [null] } })).toBeNull();
	expect(readChecklist({ ...saved, published_template_id: 1 })).toBeNull();
});

it('проверенными считает только исправные и дефектные пункты', () => {
	const partial = mark(
		mark(mark(blank(template), 'power', 'ok'), 'glass', 'skipped'),
		'sound',
		'absent'
	);
	expect(summary(partial)).toMatchObject({ checked: 1, skipped: 1, absent: 1, pending: 0 });
	expect(summary(intake)).toMatchObject({ checked: 1, defect: 1 });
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
