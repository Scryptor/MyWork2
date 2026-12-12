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

function show(over: Partial<Order> = {}, canEdit = true, state: Partial<OrderPaymentsState> = {}) {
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
			order: order(7, { final_price: 350_000, discount: 10_000, ...over }),
			payments,
			masters: [],
			canEdit
		},
		{ wrapper: Tooltip.Provider }
	);
	return payments;
}

it('shows rows, paid and remaining', () => {
	show();
	const region = screen.getByRole('region', { name: 'Платежи' });
	expect(within(region).getByRole('listitem')).toHaveTextContent('18.11 · 1 500 ₽ · Иванов');
	expect(region).toHaveTextContent('Оплачено 1 500 ₽');
	expect(region).toHaveTextContent('Остаток 1 900 ₽');
});

it('a day in another year includes the year; an empty receiver has no separator', () => {
	show({}, true, sums({ ...payment, day: '2025-11-18', received_by: '' }));
	expect(screen.getByRole('listitem')).toHaveTextContent(/^18.11.2025 · 1 500 ₽ · Не указан$/);
});

it('overpayment shows «Переплата»', () => {
	show({ final_price: 100_000 });
	expect(screen.getByRole('region', { name: 'Платежи' })).toHaveTextContent('Переплата 600 ₽');
});

it('without a final price it says «Итог не указан»', () => {
	show({ final_price: null });
	expect(screen.getByText('Итог не указан')).toBeInTheDocument();
});

it.each([
	[false, null],
	[true, '2026-11-25T13:00:00']
] as const)('no editing with edit right %s and deletion %s', (canEdit, deleted_at) => {
	show({ deleted_at }, canEdit);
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
	show({}, true, sums({ ...payment, payment_method: 'card', payment_time: '10:47:00' }));
	const row = screen.getByRole('listitem');
	expect(row).toHaveTextContent('18.11 10:47');
	expect(row).toHaveTextContent('Карта');
});
