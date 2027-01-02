import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import type { CashLine } from '$api/CashLine';
import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';
import Journal from './Journal.svelte';
import { cashAccess } from './view.js';

const row: CashLine = {
	id: 7,
	order_id: 91,
	kind: 'payment',
	day: '2026-03-22',
	payment_time: null,
	created_at: '2026-03-22T11:03:00',
	point_id: 1,
	point: 'Мост',
	target_point_id: null,
	target_point: null,
	method: 'cash',
	amount: 50000,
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
	refundable: 50000,
	warranty_order_id: null
};
const full = cashAccess(['cash_view', 'cash', 'cash_manage'], true);

it('у сотрудника с правом просмотра доступно меню операции без кнопок с клавиатуры', async () => {
	const ui = userEvent.setup();
	render(
		Journal,
		{
			rows: [{ ...row, kind: 'expense', order_id: null, refundable: 0, can_reverse: false }],
			total: 1,
			scope: 1,
			access: cashAccess(['cash_view'], true),
			loading: false,
			onorder: vi.fn(),
			onaction: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	await ui.tab();
	await ui.keyboard('{Shift>}{F10}{/Shift}');
	const menu = menuRuntime.current!;
	expect(menu.items.map((item) => item.label)).toContain('Скопировать сумму');
	menuRuntime.close(menu, true);
	expect(menu.owner).toHaveFocus();
});

it.each([
	['изменения доступной суммы', row, { rows: [{ ...row, refundable: 20000 }] }],
	['потери права на возврат', row, { access: cashAccess(['cash_view'], true) }],
	[
		'отмены операции',
		{ ...row, refundable: 0 },
		{ rows: [{ ...row, refundable: 0, can_reverse: false }] }
	]
] as const)('не открывает старый диалог после %s', async (_, source, change) => {
	const onaction = vi.fn();
	const { rerender } = render(
		Journal,
		{
			rows: [source],
			total: 1,
			scope: 1,
			access: full,
			loading: false,
			onorder: vi.fn(),
			onaction
		},
		{ wrapper: Tooltip.Provider }
	);
	const label = source.refundable ? 'Вернуть деньги…' : 'Отменить операцию…';
	async function open() {
		await fireEvent.contextMenu(screen.getByText('Оплата заказа'));
		const menu = menuRuntime.current!;
		const action = menu.items.find((item) => item.label === label);
		expect(action).toBeDefined();
		return () => menuRuntime.select(menu, action!);
	}
	const stale = await open();
	await rerender(change);
	await stale();
	expect(onaction).not.toHaveBeenCalled();
	await rerender({ rows: [source], access: full });
	const current = await open();
	await current();
	expect(onaction).toHaveBeenCalledExactlyOnceWith({
		kind: source.refundable ? 'refund' : 'reverse',
		point: 1,
		source
	});
});
