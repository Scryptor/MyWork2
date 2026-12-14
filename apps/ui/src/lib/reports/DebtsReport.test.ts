import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import DebtsReport from './DebtsReport.svelte';

it('открывает спорные заказы отдельно от суммы долгов и выбранного клиента', async () => {
	const onorder = vi.fn();
	render(DebtsReport, {
		report: {
			total: 80_000,
			clients: [
				{
					client_id: 2,
					client_name: 'Иван',
					total: 80_000,
					orders: [{ id: 7, remaining: 80_000, issued_at: null }]
				}
			],
			review: [
				{
					id: 8,
					client_id: 2,
					client_name: 'Иван',
					issued_at: null,
					remaining: 500_000,
					reason: 'Изменена цена'
				},
				{
					id: 9,
					client_id: 3,
					client_name: 'Антон',
					issued_at: null,
					remaining: null,
					reason: 'Проверьте цену'
				}
			]
		},
		clientId: 2,
		onclient: vi.fn(),
		onorder
	});
	const debts = screen.getByRole('table', { name: 'Задолженность клиентов' });
	expect(within(debts).getByRole('row', { name: /Итого/ })).toHaveTextContent('800 ₽');
	expect(debts).not.toHaveTextContent('5 000 ₽');
	const review = screen.getByRole('table', { name: 'Требуют сверки' });
	expect(review).toHaveTextContent('Изменена цена');
	expect(review).toHaveTextContent('5 000 ₽');
	expect(review).toHaveTextContent('Проверьте цену');
	await userEvent.click(within(review).getByRole('button', { name: '№ 9' }));
	expect(onorder).toHaveBeenCalledWith(9, [8, 9]);
});
