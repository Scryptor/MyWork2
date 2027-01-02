// @vitest-environment node
import { expect, it, vi } from 'vitest';
import type { Permission } from '$api/Permission';
import type { OrderListItem } from '$api/OrderListItem';
import { item, STATUSES } from '#lib/app/fixtures.test-helper.js';
import { orderActions } from './order-actions.js';
import { phoneCommands } from './contacts.js';

const focus = vi.fn();
const patch = vi.fn();
const full: Permission[] = [
	'orders_edit',
	'orders_create',
	'order_master_assign',
	'cash',
	'stock_view',
	'orders_delete'
];
function actions(over: Partial<OrderListItem> = {}, permissions = full) {
	return orderActions(item(7, over), {
		permissions,
		userId: 2,
		masters: [
			{ id: 2, active: true, display_name: 'Свой' },
			{ id: 4, active: false, display_name: 'Архив' }
		],
		statuses: [
			...STATUSES,
			{ ...STATUSES[0]!, id: 8, warranty_intake: true },
			{ ...STATUSES[1]!, id: 9, archived: true }
		],
		focus,
		patch
	});
}
it('ручное добавление команды не обходит права, мастер без права назначения берёт только свободный заказ', () => {
	const read = actions({}, []).commands;
	for (const key of [
		'status',
		'status:3',
		'take',
		'assign',
		'parts',
		'prepay',
		'comment',
		'issue',
		'delete',
		'marks',
		'callFlag'
	])
		expect(read[key]).toBeFalsy();
	const mine = actions({}, ['orders_edit']).commands;
	expect(mine.assign).toBeFalsy();
	if (mine.take) mine.take.run?.();
	expect(patch).toHaveBeenCalledExactlyOnceWith({ master_user_id: 2 });
	expect(actions({ master_user_id: 9 }, ['orders_edit']).commands.take).toBeFalsy();
	expect(actions({ master: 'Имя без учётной записи' }, ['orders_edit']).commands.take).toBeFalsy();
});
it('мастер с правом назначения может снять перенесённое имя без номера пользователя', () => {
	patch.mockClear();
	const { commands, conditions } = actions({ master: 'Мастер без номера', master_user_id: null });
	expect(conditions).not.toContain('free');
	const clear = commands.assign && commands.assign.children?.[0];
	expect(clear).toMatchObject({ checked: false, disabled: false });
	if (clear) clear.run?.();
	expect(patch).toHaveBeenCalledExactlyOnceWith({ master_user_id: null });
});
it('не предлагает предоплату и оплату, пока вид статуса неизвестен', () => {
	const { commands, conditions } = actions({ status_id: 999 });
	expect(commands.prepay || commands.pay).toBeFalsy();
	expect(conditions).not.toContain('active');
});
it('прямая смена статуса использует ту же выдачу, гарантийная приёмка и архив не подставляются', () => {
	const opened = actions().commands;
	expect(opened['status:8']).toBeFalsy();
	expect(opened['status:9']).toBeFalsy();
	expect(opened.prepay).toBeTruthy();
	expect(opened.pay).toBeFalsy();
	if (opened['status:4']) opened['status:4'].run?.();
	expect(focus).toHaveBeenCalledWith({ kind: 'status', statusId: 4 });
	const issued = actions({ status_id: 4 }).commands;
	expect(issued.issue).toBeFalsy();
	expect(issued.status).toBeFalsy();
	expect(issued.warranty && issued.pay && issued.resume).toBeTruthy();
	const pending = actions({ details: { ...item(7).details, warranty_state: 'pending' } }).commands;
	expect(pending['status:4']).toBeFalsy();
	expect(pending.issue || pending.prepay).toBeFalsy();
	expect(pending['status:8']).toBeTruthy();
});
it('по выкупу сохраняет отметки, скрывает назначение мастера, выдачу, гарантию, возврат, платёж и удаление', () => {
	const { commands } = actions({
		status_id: 4,
		settlement: {
			kind: 'buyout',
			buyout: 20000,
			verified_debt: 0,
			verified_paid: 0,
			can_verify: false,
			decision_id: 3,
			reason: '',
			waiver: 0
		}
	});
	for (const key of ['issue', 'resume', 'warranty', 'pay', 'delete', 'take', 'assign'])
		expect.soft(commands[key]).toBeFalsy();
	for (const key of ['marks', 'callFlag', 'partsFlag']) expect(commands[key]).toBeTruthy();
});
it('копирование и звонок для одного номера работают напрямую, для двух дают выбор', () => {
	const one = { phone: '79000000011', country: 'RU', note: 'основной' };
	expect(phoneCommands([]).call).toBeFalsy();
	const { phone } = phoneCommands([one]);
	expect(phone && phone.run).toBeTypeOf('function');
	const menu = phoneCommands([one, { phone: '212131', country: 'none', note: 'офис' }]);
	expect(menu.call && menu.call.children).toHaveLength(2);
	expect(menu.phone && menu.phone.children?.[1]?.label).toContain('офис');
});
