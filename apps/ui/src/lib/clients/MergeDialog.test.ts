import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { beforeEach, expect, it, vi } from 'vitest';
import type { Client } from '$api/Client';
import { ApiError } from '#lib/api/client.js';
import { client } from '#lib/app/fixtures.test-helper.js';
import MergeDialog from './MergeDialog.svelte';

const api = vi.hoisted(() => ({ getClient: vi.fn(), mergeClients: vi.fn(), listOrders: vi.fn() }));
vi.mock('#lib/api/clients.js', () => api);
vi.mock('#lib/api/orders.js', () => api);

beforeEach(() => {
	vi.resetAllMocks();
	api.getClient
		.mockResolvedValueOnce(client(1, { address: 'Первый' }))
		.mockResolvedValueOnce(client(2, { address: 'Второй' }));
	api.listOrders.mockResolvedValue({ items: [], total: 1 });
	api.mergeClients
		.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Клиент изменился', null))
		.mockResolvedValue(client(1, { version: 5 }));
});

const merge = () => screen.getByRole('button', { name: 'Объединить' });
async function submit() {
	await fireEvent.click(merge());
	const question = await screen.findByRole('alertdialog');
	await fireEvent.click(within(question).getByRole('button', { name: 'Объединить' }));
	await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
}

async function show() {
	const onmerged = vi.fn();
	render(
		MergeDialog,
		{ open: true, ids: [1, 2], counts: { 1: 1, 2: 1 }, onmerged },
		{ wrapper: Tooltip.Provider }
	);
	await fireEvent.click(await screen.findByRole('radio', { name: 'Адрес: взять у клиента № 2' }));
	await submit();
	return onmerged;
}

it('после конфликта не объединяет устаревшие карточки и повторяет чтение с сохранением выбора', async () => {
	const pending = Promise.withResolvers<Client>();
	api.getClient
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет сети', null))
		.mockResolvedValueOnce(client(2))
		.mockReturnValueOnce(pending.promise)
		.mockResolvedValueOnce(client(2, { version: 8, address: 'Исправленный второй' }));
	const onmerged = await show();
	expect(screen.getByText('Не удалось загрузить клиентов')).toBeVisible();
	expect(screen.getByText('Нет сети')).toBeVisible();
	expect(merge()).toBeDisabled();
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(screen.queryByRole('alertdialog')).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(merge()).toBeDisabled();
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(screen.queryByRole('alertdialog')).toBeNull();
	pending.resolve(client(1, { version: 4, address: 'Первый' }));
	await waitFor(() => expect(merge()).toBeEnabled());
	await submit();
	expect(api.mergeClients).toHaveBeenNthCalledWith(
		2,
		expect.objectContaining({
			target_id: 1,
			target_version: 4,
			sources: [{ id: 2, version: 8 }],
			address: 'Исправленный второй'
		})
	);
	expect(onmerged).toHaveBeenCalledOnce();
});

it('после отказа в доступе при перечитывании скрывает прежние поля', async () => {
	api.getClient
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет доступа', null))
		.mockResolvedValueOnce(client(2));
	await show();
	expect(screen.queryByText('Первый')).toBeNull();
	expect(screen.queryByText('Второй')).toBeNull();
	expect(merge()).toBeDisabled();
});

it.each([false, true])(
	'сервер с поддержкой стран %s, разные номера с одинаковым окончанием',
	async (supportsPhoneCountries) => {
		api.getClient
			.mockReset()
			.mockResolvedValueOnce(client(1, { phones: [{ phone: '72025550143', note: '' }] }))
			.mockResolvedValueOnce(client(2, { phones: [{ phone: '12025550143', note: '' }] }));
		render(
			MergeDialog,
			{
				open: true,
				ids: [1, 2],
				counts: { 1: 1, 2: 2 },
				onmerged: vi.fn(),
				supportsPhoneCountries
			},
			{ wrapper: Tooltip.Provider }
		);
		await screen.findByRole('radio', { name: 'Адрес: взять у клиента № 2' });
		if (supportsPhoneCountries) {
			expect(merge()).toBeEnabled();
		} else {
			expect(merge()).toBeDisabled();
			expect(screen.getByText(/Обновите сервер перед объединением/)).toBeVisible();
			await userEvent.keyboard('{Control>}{Enter}{/Control}');
			expect(screen.queryByRole('alertdialog')).toBeNull();
			expect(api.mergeClients).not.toHaveBeenCalled();
		}
	}
);
