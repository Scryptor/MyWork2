// @vitest-environment node
import { expect, it } from 'vitest';
import type { DiagnosticCandidate } from '$api/DiagnosticCandidate';
import type { DiagnosticTarget } from '$api/DiagnosticTarget';
import { receipt } from './examples.test-helper.js';
import { orderNumber, assignment, warnings, fileProblem } from './review.js';

const current: DiagnosticCandidate = {
	id: 1050,
	version: 21,
	brand: 'Orion',
	model: 'N15',
	serial: 'TEST-101',
	device_type: 'Ноутбук'
};
const target: DiagnosticTarget = {
	receipt: receipt(),
	matches: [current],
	more_matches: false,
	selected: current,
	current_order: null,
	warnings: ['different_order', 'serial_mismatch'],
	latest_revision: 1
};
it('только вручную введённый положительный номер, без трактовки дроби или показателя степени', () => {
	expect(orderNumber(' 1050 ')).toBe(1050);
	for (const invalid of ['', '0', '-1', '1e2', '+2', '10.5', 'О1050', '1 050', '9007199254740993'])
		expect(orderNumber(invalid)).toBeNull();
});
it('до сверки предупреждений не отправляет принятие, затем использует обе версии и ровно проверенные условия', () => {
	expect(assignment(receipt(), target, false, '', false)).toBeNull();
	expect(assignment(receipt(), { ...target, selected: null }, true, '', false)).toBeNull();
	expect(assignment(receipt(), target, true, ' после ремонта ', false)).toEqual({
		kind: 'accept',
		order_id: 1050,
		order_version: 21,
		version: 1,
		reviewed: target.warnings,
		note: 'после ремонта'
	});
	expect(assignment(receipt(), { ...target, warnings: [] }, false, '', false)?.kind).toBe('accept');
	expect(assignment(receipt(), target, true, 'x'.repeat(501), false)).toBeNull();
	expect(assignment(receipt(), target, true, 'x\t', false)?.kind).toBe('accept');
	expect(assignment(receipt(), target, true, 'a\tb', false)).toBeNull();
});
it('не отправляет решение по другой квитанции или после смены версии', () => {
	expect(assignment(receipt(4), target, true, '', false)).toBeNull();
	expect(assignment({ ...receipt(), version: 2 }, target, true, '', false)).toBeNull();
	expect(assignment(receipt(), null, true, '', false)).toBeNull();
});
it('для переноса проверяет первоначальную привязку, требует другой заказ и причину', () => {
	const accepted = { ...receipt(3, 1050), version: 2 };
	const next = {
		...target,
		receipt: accepted,
		current_order: current,
		selected: { ...current, id: 36, version: 12 }
	};
	expect(assignment(accepted, next, true, '   ', true)).toBeNull();
	expect(assignment(accepted, next, false, 'ошибка', true)).toBeNull();
	expect(assignment(accepted, { ...next, selected: current }, true, 'ошибка', true)).toBeNull();
	expect(assignment(accepted, { ...next, current_order: null }, true, 'ошибка', true)).toBeNull();
	expect(assignment(accepted, next, true, 'ошибка', false)).toBeNull();
	expect(assignment(accepted, next, true, 'ошибка', true)).toEqual({
		kind: 'move',
		version: 2,
		from_order_id: 1050,
		from_order_version: 21,
		order_id: 36,
		order_version: 12,
		reviewed: target.warnings,
		reason: 'ошибка'
	});
});
it('каждому расхождению даёт собственное объяснение', () => {
	expect(new Set(Object.values(warnings)).size).toBe(6);
	expect(warnings.ambiguous_barcode).toMatch(/штрихкод/i);
	expect(warnings.other_revision_order).toMatch(/заказ/i);
});
it('отклоняет слишком большой, пустой и чужой файл до загрузки', () => {
	const max = 64 * 1024 * 1024;
	expect(fileProblem({ name: 'пример.MWDIAG', size: max })).toBeNull();
	expect(fileProblem({ name: 'a.mwdiag', size: max + 1 })).toMatch(/64/);
	expect(fileProblem({ name: 'a.mwdiag', size: 0 })).toMatch(/пуст/i);
	expect(fileProblem({ name: 'a.mwdiag.exe', size: 20 })).toMatch(/\.mwdiag/);
});
