import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { item } from '#lib/app/fixtures.test-helper.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import BulkIssuedDateDialog from './BulkIssuedDateDialog.svelte';

it('без права на кассу передаёт только невыданные заказы без суммы и даты', async () => {
	const onchoose = vi.fn();
	const items = [item(1), item(2, { paid: 5000 }), item(3, { status_id: 4 })];
	render(BulkIssuedDateDialog, {
		open: true,
		status: 'Выдан',
		items,
		onchoose,
		canCash: false,
		isIssued: (id) => id === 4
	});
	expect(screen.queryByRole('textbox')).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Не ставить' }));
	expect(onchoose).toHaveBeenCalledWith(
		false,
		new Map([
			[1, {}],
			[2, {}]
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
	await ui.click(screen.getAllByRole('radio', { name: 'Карта' })[1]!);
	const dialog = screen.getByRole('dialog');
	expect(dialog).toHaveTextContent('Принимаем 135,01 ₽');
	expect(dialog).toHaveTextContent('Останется к оплате 164,99 ₽');
	await ui.keyboard('{Control>}{Enter}{/Control}');
	expect(onchoose).toHaveBeenCalledWith(
		true,
		new Map([
			[
				1,
				{ expected_paid: 5000, payment: 10000, payment_method: 'cash', payment_time: '09:05:00' }
			],
			[2, { expected_paid: 5000, payment: 3501, payment_method: 'card', payment_time: '09:05:00' }],
			[3, { expected_paid: 5000 }]
		])
	);
});
