// @vitest-environment node
import { it, expect, vi } from 'vitest';
import type { CashLine } from '$api/CashLine';
import { cashAccess } from '#lib/cash/view.js';
import { defaults } from './catalog.js';
import { resolveMenu } from './model.js';
import { debtMessage } from './templates.js';
import { cashMenu, cashOperation, debtMenu } from './sections.js';
import type { Assignment } from '$api/Assignment';
import type { LabelJob } from '$api/LabelJob';
import { assignmentMenu, dictionaryMenu, dictionaryFilter, jobMenu, templateMenu } from './work.js';

const row: CashLine = {
	id: 91,
	order_id: 24,
	kind: 'payment',
	day: '2026-03-22',
	payment_time: null,
	created_at: '2026-03-22T11:03:00',
	point_id: 1,
	point: 'Мост',
	target_point_id: null,
	target_point: null,
	method: 'cash',
	amount: 91500,
	category: '',
	contact: '',
	note: '',
	employee: '',
	received_by: '',
	related_id: null,
	estimated: false,
	expected: null,
	counted: null,
	can_reverse: true,
	refundable: 2000,
	warranty_order_id: null
};
const all = cashAccess(['cash_view', 'cash', 'cash_manage'], true);
it('показывает в меню кассы то же действие, что и у строки, с учётом прав, возврата и точки', () => {
	expect(cashOperation(row, all)).toBe('refund');
	expect(cashOperation(row, cashAccess(['cash_view'], true))).toBeNull();
	expect(
		cashOperation(
			{ ...row, kind: 'refund', refundable: 0 },
			cashAccess(['cash_view', 'cash_manage'], true)
		)
	).toBeNull();
	expect(cashOperation({ ...row, refundable: 0 }, all)).toBe('reverse');
	const onaction = vi.fn();
	const onorder = vi.fn();
	const { commands, fields } = cashMenu(row, all, { onaction, onorder });
	if (commands.refund) commands.refund.run?.();
	if (commands.order) commands.order.run?.();
	expect(commands.reverse).toBeFalsy();
	expect(onaction).toHaveBeenCalledExactlyOnceWith({ kind: 'refund', point: 1, source: row });
	expect(onorder).toHaveBeenCalledWith(24);
	expect(fields['касса.сумма']).toBe('915 ₽');
	expect(cashMenu(row, null, { onorder }).commands.refund).toBeFalsy();
});

it.each([
	[null, '500 ₽'],
	[1, '−500 ₽']
] as const)('сумма перемещения в меню учитывает выбранную точку %s', (scope, expected) => {
	const transfer: CashLine = {
		...row,
		kind: 'transfer',
		target_point_id: 2,
		target_point: 'Север',
		order_id: null,
		refundable: 0,
		amount: -50000
	};
	expect(cashMenu(transfer, all, { onorder: vi.fn(), scope }).fields['касса.сумма']).toBe(expected);
});

it('доступ к шагам не даёт закрыть всё поручение одной командой', () => {
	const task: Assignment = {
		id: 1,
		title: 'Проверить приёмку',
		whole_team: true,
		assignees: [],
		author_id: null,
		author_name: 'Пример',
		due_at: null,
		urgent: true,
		steps: [],
		note: '',
		done: false,
		overdue: false,
		today: false,
		can_complete: true,
		version: 1
	};
	const actions = { open: vi.fn(), steps: vi.fn(), mark: vi.fn(), duplicate: vi.fn(), busy: false };
	const menu = assignmentMenu(task, actions);
	expect(menu.commands.complete).toBeTruthy();
	expect(menu.commands.steps).toBeFalsy();
	expect(menu.fields['поручение.исполнители']).toBe('Вся смена');
	expect(assignmentMenu({ ...task, done: true }, actions).commands.reopen).toBeTruthy();
	expect(assignmentMenu({ ...task, can_complete: false }, actions).commands.complete).toBeFalsy();
	const group = assignmentMenu(
		{
			...task,
			steps: [
				{ title: 'Проверить разъёмы', done: true },
				{ title: 'Проверить звук', done: false }
			]
		},
		actions
	);
	expect(group.commands.complete).toBeFalsy();
	expect(group.commands.steps).toBeTruthy();
	if (group.commands.steps) group.commands.steps.run?.();
	expect(actions.steps).toHaveBeenCalledOnce();
	expect(group.fields['поручение.шаги']).toBe('✓ Проверить разъёмы\n• Проверить звук');
});

it('из общего шаблона можно сделать копию, а печать, переименование и удаление требуют своих прав', () => {
	const actions = { open: vi.fn(), duplicate: vi.fn(), rename: vi.fn(), remove: vi.fn() };
	const menu = templateMenu({ name: 'Бирка', shared: true }, false, actions);
	expect(menu.commands.duplicate).toBeTruthy();
	expect(menu.commands.print).toBeFalsy();
	expect(menu.commands.rename).toBeFalsy();
	expect(menu.commands.remove).toBeFalsy();
	const mine = templateMenu({ name: 'Бирка', shared: false }, false, {
		...actions,
		print: vi.fn()
	});
	expect(mine.commands.rename).toBeTruthy();
	expect(mine.commands.print).toBeTruthy();
});

it.each([
	['queued', true, ['cancel']],
	['reserved', false, []],
	['blocked', true, ['resume', 'cancel']],
	['blocked', false, ['cancel']],
	['sending', true, []],
	['complete', true, ['repeat']],
	['unknown', true, ['repeat']]
] as const)(
	'очередь печати и меню согласованы для состояния %s и признака владения %s',
	(status, mine, allowed) => {
		const job: LabelJob = {
			id: 1,
			printer_id: 2,
			printer_name: 'Метка',
			author_name: 'Тест',
			count: 3,
			created_at: '2026-03-22T11:03:00',
			reason: '',
			status,
			mine
		};
		const actions = { repeat: vi.fn(), cancel: vi.fn(), resume: vi.fn(), busy: false };
		const { commands } = jobMenu(job, actions);
		expect(Object.keys(commands).filter((key) => commands[key])).toEqual(allowed);
		expect(jobMenu(job, { ...actions, repeat: undefined }).commands.repeat).toBeFalsy();
	}
);

it('справочники учитывают архив, режим просмотра и точные фильтры заказов', () => {
	const item = { id: 7, label: 'А & Б', archived: false, count: 8 };
	const actions = { archive: vi.fn(), edit: vi.fn(), duplicate: vi.fn(), orders: vi.fn() };
	const menu = dictionaryMenu(item, true, actions);
	expect(menu.commands.edit).toBeFalsy();
	expect(menu.commands.archive).toBeFalsy();
	expect(menu.commands.duplicate).toBeFalsy();
	expect(menu.commands.orders).toBeTruthy();
	const archived = dictionaryMenu({ ...item, archived: true }, false, actions);
	expect(archived.commands.archive).toBeFalsy();
	if (archived.commands.restore) archived.commands.restore.run?.();
	expect(actions.archive).toHaveBeenCalledWith(7, false);
	expect(dictionaryFilter('brand', item)).toEqual({ brand: 'А & Б' });
	expect(dictionaryFilter('device_type', item)).toEqual({ deviceType: 'А & Б' });
	expect(dictionaryFilter('status', item)).toEqual({ statusIds: [7] });
	expect(dictionaryFilter('point', item)).toEqual({ pointId: 7 });
	expect(dictionaryFilter('part_type', item)).toBeNull();
});
it('сверка не предлагает напоминание и оплату даже при положительной предварительной сумме', () => {
	const show = (review: boolean, canPay = true, entries = defaults.debts) => {
		const menu = debtMenu(
			{ id: 42, client_id: 4, client_name: 'Пример', remaining: 9300, review },
			{ open: vi.fn(), pay: canPay ? vi.fn() : undefined, line: '№ 42', valid: () => true }
		);
		return resolveMenu(menu, entries, { copy: vi.fn(), setup: vi.fn() }).map((c) => c.label);
	};
	expect(show(false)).toContain('Скопировать сообщение о долге');
	expect(show(true)).not.toContain('Скопировать сообщение о долге');
	const always = [{ ...debtMessage, when: undefined, omitEmpty: false }];
	expect(show(true, true, always)).not.toContain(debtMessage.label);
	expect(show(false, true, always)).toContain(debtMessage.label);
	expect(show(true)).not.toContain('Принять оплату…');
	expect(show(false, false)).not.toContain('Принять оплату…');
	expect(show(false)).toContain('Принять оплату…');
});
