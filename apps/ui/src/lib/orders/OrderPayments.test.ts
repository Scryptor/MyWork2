import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import type { Order } from '$api/Order';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { payment, settlement, sums } from './payments.test-helper.js';
import type { OrderPaymentsState } from './payments.svelte.js';
import { Tooltip } from 'bits-ui';
import OrderPayments from './OrderPayments.svelte';

vi.mock('#lib/app/context.svelte.js', () => ({ app: { me: { open_mode: true } } }));

beforeEach(() => serverClock.sync('2026-11-26T12:00:00'));

function show(
	total: number | null = 340_000,
	canEdit = true,
	state: Partial<OrderPaymentsState> = {},
	over: Partial<Order> = {},
	canEditOrder = true
) {
	const onresolve = vi.fn().mockResolvedValue(undefined);
	const payments = {
		...sums(payment),
		orderId: 7,
		orderVersion: 1,
		loading: false,
		loaded: true,
		adding: false,
		error: null,
		revision: 0,
		isRemoving: () => false,
		load: vi.fn(),
		add: vi.fn(),
		remove: vi.fn(),
		detach: vi.fn(),
		...state
	};
	render(
		OrderPayments,
		{
			order: order(7, over),
			total,
			prepayment: over.status_id !== 4,
			canEditOrder,
			onresolve,
			payments,
			masters: [],
			canEdit
		},
		{ wrapper: Tooltip.Provider }
	);
	return { ...payments, onresolve };
}

it('показывает историю, предоплату и остаток в одном разделе без повторения сумм', () => {
	show();
	const region = screen.getByRole('region', { name: 'Деньги' });
	expect(within(region).getByRole('listitem')).toHaveTextContent('18.11 · 1 500 ₽ · Иванов');
	expect(within(region).getByRole('list', { name: 'Платежи' })).toBeInTheDocument();
	expect(within(region).getByRole('button', { name: 'Внести предоплату…' })).toBeEnabled();
	expect(screen.queryByRole('button', { name: 'Принять оплату…' })).toBeNull();
	expect(screen.queryByRole('region', { name: 'Платежи' })).toBeNull();
	expect(region).toHaveTextContent('Предоплата 1 500 ₽');
	expect(region).toHaveTextContent('К оплате 1 900 ₽');
});

it('a day in another year includes the year; an empty receiver has no separator', () => {
	show(340_000, true, sums({ ...payment, day: '2025-11-18', received_by: '' }));
	expect(screen.getByRole('listitem')).toHaveTextContent(/^18.11.2025 · 1 500 ₽ · Не указан$/);
});

it('возврат и его отмена подписаны, удалить исходный платёж или связанные записи нельзя', () => {
	show(
		150_000,
		true,
		sums(
			payment,
			{ ...payment, id: 9, amount: -30_000, reversal_of: 8 },
			{ ...payment, id: 10, amount: 30_000, reversal_of: 9 }
		)
	);
	const list = screen.getAllByRole('listitem');
	expect(list[1]).toHaveTextContent('Возврат');
	expect(list[2]).toHaveTextContent('Отмена возврата');
	expect(screen.queryByRole('button', { name: 'Удалить платёж' })).toBeNull();
});

it('overpayment shows «Переплата»', () => {
	show(90_000);
	expect(screen.getByRole('region', { name: 'Деньги' })).toHaveTextContent('Переплата 600 ₽');
});

it('без цены видна предоплата, итог и остаток пока неизвестны', () => {
	show(null);
	const total = screen.getByRole('status', { name: 'Итого за заказ' });
	expect(total).toHaveTextContent(/Итого за заказ\s*—/);
	expect(total).toHaveTextContent('Предоплата 1 500 ₽');
	expect(total).toHaveTextContent('К оплате —');
});

it.each([
	[false, null],
	[true, '2026-11-25T13:00:00']
] as const)('no editing with edit right %s and deletion %s', (canEdit, deleted_at) => {
	show(340_000, canEdit, {}, { deleted_at });
	expect(screen.queryByRole('button', { name: 'Внести предоплату…' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Принять оплату…' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Удалить платёж' })).toBeNull();
	expect(screen.getByText(/Иванов/)).toBeInTheDocument();
});

it('delete asks first', async () => {
	const p = show();
	await userEvent.click(screen.getByRole('button', { name: 'Удалить платёж' }));
	const prompt = screen.getByRole('alertdialog');
	expect(prompt).toHaveTextContent('Удалить платёж 1 500 ₽ от 18.11?');
	expect(p.remove).not.toHaveBeenCalled();
	await userEvent.click(within(prompt).getByRole('button', { name: 'Удалить' }));
	expect(p.remove).toHaveBeenCalledWith(payment.id);
});

it('показывает фактическое время платежа и способ оплаты', () => {
	show(340_000, true, sums({ ...payment, payment_method: 'card', payment_time: '10:47:00' }));
	const row = screen.getByRole('listitem');
	expect(row).toHaveTextContent('18.11 10:47');
	expect(row).toHaveTextContent('Карта');
});

it('при ошибке обновления оставляет цену и повтор загрузки без ложного остатка', async () => {
	const p = show(340_000, true, { error: 'Ошибка загрузки' });
	const money = screen.getByRole('region', { name: 'Деньги' });
	expect(money).toHaveTextContent(/Итого за заказ\s*3 400 ₽/);
	expect(money).toHaveTextContent('К оплате —');
	expect(within(money).getByRole('button', { name: 'Внести предоплату…' })).toBeDisabled();
	await userEvent.click(within(money).getByRole('button', { name: /Повторить/ }));
	expect(p.load).toHaveBeenCalledOnce();
});

it('перенесённый заказ допускает сверку кассиром без платежа и права правки заказа', async () => {
	const p = show(
		500_000,
		true,
		sums(),
		{ status_id: 4, settlement: settlement('historical') },
		false
	);
	const money = screen.getByRole('region', { name: 'Деньги' });
	expect(money).toHaveTextContent('Окончательный расчёт неизвестен');
	expect(money).not.toHaveTextContent('К оплате 5 000 ₽');
	await userEvent.click(screen.getByRole('button', { name: /Учесть в долгах/ }));
	const dialog = within(screen.getByRole('dialog'));
	const accept = dialog.getByRole('button', { name: /Подтвердить/ });
	expect(accept).toBeDisabled();
	await userEvent.type(dialog.getByRole('textbox', { name: /Основание/ }), ' По акту ');
	const amount = dialog.getByRole('textbox', { name: /Долг на сегодня/ });
	expect(amount).toHaveValue('');
	await userEvent.type(amount, '5001');
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(accept).toBeDisabled();
	expect(p.onresolve).not.toHaveBeenCalled();
	await userEvent.clear(amount);
	await userEvent.type(amount, '800');
	await userEvent.click(accept);
	expect(p.onresolve).toHaveBeenCalledWith(1, {
		kind: 'verify_history',
		amount: 80_000,
		reason: 'По акту',
		expected_paid: 0,
		expected_decision: null
	});
	expect(p.add).not.toHaveBeenCalled();
});

it('сверенный долг учитывает только новые поступления и передаёт их сумму для защиты от повторов', async () => {
	const p = show(500_000, true, sums({ ...payment, amount: 30_000 }), {
		status_id: 4,
		settlement: settlement('verified_history', { verified_debt: 80_000, decision_id: 51 })
	});
	expect(screen.getByRole('region', { name: 'Деньги' })).toHaveTextContent('Долг 500 ₽');
	await userEvent.click(screen.getByRole('button', { name: 'Принять оплату…' }));
	const dialog = within(screen.getByRole('dialog'));
	expect(dialog.getByRole('textbox', { name: /Сумма/ })).toHaveValue('500');
	await userEvent.click(dialog.getByRole('button', { name: /^Принять/ }));
	expect(p.add).toHaveBeenCalledWith(
		expect.objectContaining({
			amount: 50_000,
			expected_paid: 30_000,
			expected_decision: 51,
			expected_version: 1
		})
	);
});

it('после отмены платежа обновлённый расчёт имеет приоритет и требует явного решения', async () => {
	const p = show(
		500_000,
		true,
		{ ...sums(), settlement: settlement('review', { decision_id: 2, reason: 'Пересмотр цены' }) },
		{ status_id: 4, settlement: settlement('settled') }
	);
	const money = screen.getByRole('region', { name: 'Деньги' });
	expect(money).toHaveTextContent('Требует сверки');
	expect(money).toHaveTextContent('Пересмотр цены');
	await userEvent.click(screen.getByRole('button', { name: /Учесть в долгах/ }));
	const dialog = within(screen.getByRole('dialog'));
	expect(screen.getByRole('dialog')).toHaveTextContent('5 000 ₽');
	expect(dialog.queryByRole('textbox', { name: /Долг на сегодня/ })).toBeNull();
	await userEvent.type(dialog.getByRole('textbox', { name: /Основание/ }), 'Договор');
	await userEvent.click(dialog.getByRole('button', { name: /Подтвердить/ }));
	expect(p.onresolve).toHaveBeenCalledWith(1, {
		kind: 'collectible',
		reason: 'Договор',
		expected_paid: 0,
		expected_decision: 2
	});
});

it('для выкупа доступны только согласованная сумма и отмена с основанием', async () => {
	const p = show(150_000, true, sums(payment), {
		status_id: 4,
		settlement: settlement('buyout', { buyout: 400_000, decision_id: 72 })
	});
	const money = screen.getByRole('region', { name: 'Деньги' });
	expect(money).toHaveTextContent('Согласовано к выплате 4 000 ₽');
	expect(screen.queryByRole('button', { name: 'Принять оплату…' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Удалить платёж' })).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: /Отменить выкуп/ }));
	const dialog = within(screen.getByRole('dialog'));
	await userEvent.type(dialog.getByRole('textbox', { name: /Основание/ }), 'По просьбе клиента');
	await userEvent.click(dialog.getByRole('button', { name: /Подтвердить/ }));
	expect(p.onresolve).toHaveBeenCalledWith(1, {
		kind: 'cancel_buyout',
		reason: 'По просьбе клиента',
		expected_paid: 150_000,
		expected_decision: 72
	});
});

it.each(['review', 'previous', 'buyout'] as const)(
	'одного права кассы недостаточно для пересмотра %s',
	(kind) => {
		show(
			500_000,
			true,
			sums(),
			{ status_id: 4, settlement: settlement(kind, { can_verify: kind === 'previous' }) },
			false
		);
		expect(
			screen.queryByRole('button', { name: /Учесть в долгах|Сверить|Отменить выкуп|Уступить/ })
		).toBeNull();
	}
);

it('удаление денег из ранее закрытого расчёта требует сверки без автоматического долга', () => {
	show(350_000, true, sums(payment), { status_id: 4, settlement: settlement('settled') });
	const money = screen.getByRole('region', { name: 'Деньги' });
	expect(money).toHaveTextContent('Требует сверки');
	expect(money).toHaveTextContent('Расчётный остаток 2 000 ₽');
	expect(money).not.toHaveTextContent('Долг 2 000 ₽');
});

it('перенесённый расчёт по прежним правилам остаётся доступен только с обоими правами после правки цены', () => {
	show(
		500_000,
		true,
		sums(),
		{ status_id: 4, settlement: settlement('review', { can_verify: true }) },
		false
	);
	expect(screen.queryByRole('button', { name: /Сверить ещё раз/ })).toBeNull();
});

it('серверу без версии в платежах не отправляются новые поля сверки', async () => {
	const add = vi.fn();
	show(500_000, true, { ...sums(), add, orderVersion: undefined }, { status_id: 4 });
	await userEvent.click(screen.getByRole('button', { name: 'Принять оплату…' }));
	await userEvent.click(
		within(screen.getByRole('dialog')).getByRole('button', { name: /^Принять/ })
	);
	const input = add.mock.calls[0]![0];
	expect(input.amount).toBe(500_000);
	expect(input).not.toHaveProperty('expected_paid');
	expect(input).not.toHaveProperty('expected_version');
	expect(input).not.toHaveProperty('expected_decision');
});

it('пересмотр старых данных показывает прежнюю сверку, но не предлагает принять полную цену', async () => {
	const p = show(500_000, true, sums(), {
		status_id: 4,
		settlement: settlement('review', {
			can_verify: true,
			decision_id: 20,
			verified_debt: 80_000,
			verified_paid: 30_000
		})
	});
	const money = screen.getByRole('region', { name: 'Деньги' });
	expect(money).toHaveTextContent('Долг на дату сверки 800 ₽');
	expect(money).toHaveTextContent('Оплачено на дату сверки 300 ₽');
	await userEvent.click(screen.getByRole('button', { name: 'Принять оплату…' }));
	const dialog = within(screen.getByRole('dialog'));
	expect(dialog.getByRole('textbox', { name: /Сумма/ })).toHaveValue('');
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(p.add).not.toHaveBeenCalled();
});
