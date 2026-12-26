import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { item } from '#lib/app/fixtures.test-helper.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import BulkIssuedDateDialog from './BulkIssuedDateDialog.svelte';

it.each(['10000', '12р'])('«Принять остаток» исправляет ошибочную сумму %s', async (text) => {
	const onchoose = vi.fn();
	render(BulkIssuedDateDialog, {
		open: true,
		status: 'Выдан',
		items: [item(1, { final_price: 100000 })],
		onchoose,
		canCash: true
	});
	const amount = screen.getByRole('textbox', { name: 'Оплата по заказу № 1' });
	await userEvent.type(amount, text);
	await userEvent.tab();
	const send = screen.getByRole('button', { name: 'Не ставить' });
	expect(send).toBeDisabled();
	expect(screen.getByText('Введите сумму не больше остатка по заказу')).toBeVisible();
	await userEvent.click(screen.getByRole('button', { name: 'Принять остаток' }));
	expect(amount).toHaveValue('1\u202f000');
	expect(amount).not.toHaveAttribute('aria-invalid');
	expect(screen.queryByText('Введите сумму не больше остатка по заказу')).toBeNull();
	expect(send).toBeDisabled();
	await userEvent.click(screen.getByRole('radio', { name: 'Наличные' }));
	expect(screen.getByRole('button', { name: /^Сейчас/ })).toBeEnabled();
	expect(send).toBeEnabled();
	await userEvent.click(send);
	expect(onchoose.mock.calls[0]?.[1].get(1)).toMatchObject({ payment: 100000, expected_paid: 0 });
});

it('без права на кассу показывает остаток и отправляет решение с проверкой платежей', async () => {
	const onchoose = vi.fn();
	const items = [item(1), item(2, { paid: 5000, final_price: 15000 }), item(3, { status_id: 4 })];
	render(BulkIssuedDateDialog, {
		open: true,
		status: 'Выдан',
		items,
		onchoose,
		canCash: false,
		isIssued: (id) => id === 4
	});
	expect(screen.queryByRole('textbox')).toBeNull();
	await userEvent.click(screen.getByRole('checkbox', { name: /Оставить в долг 100\s₽/ }));
	await userEvent.click(screen.getByRole('button', { name: 'Не ставить' }));
	expect(onchoose).toHaveBeenCalledWith(
		false,
		new Map([
			[1, { expected_paid: 0 }],
			[2, { expected_paid: 5000, settlement: { kind: 'collectible' } }]
		])
	);
});

it('показывает приём денег и остаток при полной, частичной и отложенной оплате', async () => {
	serverClock.sync('2026-12-11T09:05:00');
	const onchoose = vi.fn();
	const items = [1, 2, 3].map((id) =>
		item(id, { paid: 5000, discount: 1000, urgency_fee: 2000, final_price: 14000 })
	);
	render(BulkIssuedDateDialog, { open: true, status: 'Выдан', items, onchoose, canCash: true });
	const ui = userEvent.setup();
	await ui.type(screen.getByRole('textbox', { name: 'Оплата по заказу № 1' }), '100');
	await ui.type(screen.getByRole('textbox', { name: 'Оплата по заказу № 2' }), '35,01');
	expect(screen.queryByRole('radio', { checked: true })).toBeNull();
	await ui.click(screen.getByRole('checkbox', { name: /Оставить в долг 64,99\s₽/ }));
	await ui.click(screen.getByRole('checkbox', { name: /Оставить в долг 100\s₽/ }));
	const dialog = screen.getByRole('dialog');
	expect(dialog).toHaveTextContent('Принимаем 135,01 ₽');
	expect(dialog).toHaveTextContent('Останется к оплате 164,99 ₽');
	const methods = screen.getAllByRole('radiogroup', { name: 'Способ оплаты' });
	expect(methods).toHaveLength(2);
	for (const group of methods) expect(group).toHaveAccessibleDescription('Выберите способ оплаты');
	await ui.click(screen.getAllByRole('radio', { name: 'Наличные' })[0]!);
	expect(screen.getByRole('button', { name: 'Не ставить' })).toBeDisabled();
	expect(screen.getByRole('button', { name: /^Сейчас/ })).toBeDisabled();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(onchoose).not.toHaveBeenCalled();
	await ui.click(screen.getAllByRole('radio', { name: 'Перевод' })[1]!);
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(onchoose).toHaveBeenCalledWith(
		true,
		new Map([
			[
				1,
				{ expected_paid: 5000, payment: 10000, payment_method: 'cash', payment_time: '09:05:00' }
			],
			[
				2,
				{
					expected_paid: 5000,
					payment: 3501,
					settlement: { kind: 'collectible' },
					payment_method: 'transfer',
					payment_time: '09:05:00'
				}
			],
			[3, { expected_paid: 5000, settlement: { kind: 'collectible' } }]
		])
	);
});

it('оставляет строку без решения в работе, при изменении суммы снимает согласие на долг', async () => {
	const onchoose = vi.fn();
	const items = [item(1, { final_price: 10000 }), item(2, { final_price: 5000 })];
	render(BulkIssuedDateDialog, { open: true, status: 'Выдан', items, onchoose, canCash: true });
	const ui = userEvent.setup();
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(onchoose).not.toHaveBeenCalled();
	expect(screen.getByRole('button', { name: 'Не ставить' })).toBeDisabled();
	await ui.click(screen.getByRole('checkbox', { name: /Оставить в долг 100\s₽/ }));
	await ui.type(screen.getByRole('textbox', { name: 'Оплата по заказу № 1' }), '10');
	expect(screen.getByRole('checkbox', { name: /Оставить в долг 90\s₽/ })).not.toBeChecked();
	await ui.click(screen.getByRole('checkbox', { name: /Оставить в долг 50\s₽/ }));
	expect(screen.getByRole('dialog')).toHaveTextContent('Принимаем 0 ₽');
	expect(screen.queryByText('Выберите способ оплаты')).toBeNull();
	await ui.click(screen.getByRole('button', { name: 'Не ставить' }));
	expect(onchoose).toHaveBeenCalledExactlyOnceWith(
		false,
		new Map([[2, { expected_paid: 0, settlement: { kind: 'collectible' } }]])
	);
});
