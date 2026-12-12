import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import type { Order } from '$api/Order';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { payment, sums } from './payments.test-helper.js';
import type { OrderPaymentsState } from './payments.svelte.js';
import { Tooltip } from 'bits-ui';
import OrderPayments from './OrderPayments.svelte';

beforeEach(() => serverClock.sync('2026-11-26T12:00:00'));

function show(
	total: number | null = 340_000,
	canEdit = true,
	state: Partial<OrderPaymentsState> = {},
	over: Partial<Order> = {}
) {
	const payments = {
		...sums(payment),
		orderId: 7,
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
			prepayment: true,
			payments,
			masters: [],
			canEdit
		},
		{ wrapper: Tooltip.Provider }
	);
	return payments;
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
