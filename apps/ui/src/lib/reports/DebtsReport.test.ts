import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import type { DebtReport } from '$api/DebtReport';
import * as clients from '#lib/api/clients.js';
import { app } from '#lib/app/context.svelte.js';
import { client } from '#lib/app/fixtures.test-helper.js';
import { menuCommand } from './menu.test-helper.js';
import DebtsReport from './DebtsReport.svelte';

afterEach(() => vi.restoreAllMocks());

function report(remaining = 80000, client_id = 2): DebtReport {
	return {
		total: remaining,
		clients: [
			{
				client_id,
				client_name: 'Пример',
				total: remaining,
				orders: [{ id: 7, remaining, issued_at: null }]
			}
		],
		review: [
			{
				id: 8,
				client_id,
				client_name: 'Пример',
				issued_at: null,
				remaining: 50000,
				reason: 'Сверка'
			}
		]
	};
}

function show() {
	userEvent.setup();
	vi.spyOn(app, 'can').mockReturnValue(true);
	return render(DebtsReport, {
		report: report(),
		clientId: 2,
		onclient: vi.fn(),
		onorder: vi.fn()
	});
}

it('копирует все ячейки заказа и сверки в порядке столбцов', async () => {
	show();
	for (const [name, line] of [
		['№ 7', '№ 7\t—\t800 ₽'],
		['№ 8', '№ 8\tПример № 2\t—\tСверка\t500 ₽']
	] as const) {
		const copy = await menuCommand(screen.getByRole('button', { name }), 'Скопировать строку');
		await copy();
		expect(await navigator.clipboard.readText()).toBe(line);
	}
});

it.each([
	['частичного погашения', report(20000), '200 ₽'],
	['смены клиента с тем же именем', report(80000, 3), '800 ₽']
] as const)('не копирует прежнее требование после %s', async (_, next, amount) => {
	const { rerender } = show();
	const button = screen.getByRole('button', { name: '№ 7' });
	const message = 'Скопировать сообщение о долге';
	const copy = await menuCommand(button, message);
	await navigator.clipboard.writeText('До обновления');
	await rerender({ report: next });
	await copy();
	expect(await navigator.clipboard.readText()).toBe('До обновления');
	const retry = await menuCommand(screen.getByRole('button', { name: '№ 7' }), message);
	await retry();
	expect(await navigator.clipboard.readText()).toContain('осталось оплатить ' + amount);
});

it.each([
	[
		'переводе на сверку',
		{ total: 0, clients: [], review: [{ ...report().review[0]!, id: 7 }] } as DebtReport,
		2
	],
	['изменении остатка', report(20000), 2],
	['ответе с данными другого клиента', report(), 3]
] as const)('не записывает запоздалый телефон при %s', async (_, next, responseId) => {
	const { rerender } = show();
	const reply = Promise.withResolvers<ReturnType<typeof client>>();
	const person = client(2, { full_name: 'Пример', phones: [{ phone: '70000000000', note: '' }] });
	const getClient = vi
		.spyOn(clients, 'getClient')
		.mockReturnValueOnce(reply.promise)
		.mockResolvedValue(person);
	const phone = () =>
		menuCommand(screen.getByRole('button', { name: '№ 7' }), 'Скопировать телефон');
	await navigator.clipboard.writeText('До запроса');
	const copy = await phone();
	const pending = copy();
	expect(getClient).toHaveBeenCalledWith(2, expect.any(AbortSignal));
	await rerender({ report: next });
	reply.resolve({ ...person, id: responseId });
	await pending;
	expect(await navigator.clipboard.readText()).toBe('До запроса');
	const retry = await phone();
	await retry();
	expect(await navigator.clipboard.readText()).toBe('+70000000000');
});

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
