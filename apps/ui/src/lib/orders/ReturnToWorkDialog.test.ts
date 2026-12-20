import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { order, STATUSES } from '#lib/app/fixtures.test-helper.js';
import ReturnToWorkDialog from './ReturnToWorkDialog.svelte';

const orderHistory = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/orders.js', () => ({ orderHistory }));
const previous = {
	items: [{ action: 'order.status_changed', details: { from: 3, to: 4 } }],
	total: 1
};

function show(onreturn = vi.fn<(id: number) => Promise<void>>()) {
	render(ReturnToWorkDialog, {
		open: true,
		order: order(1, { status_id: 4 }),
		statuses: STATUSES.filter((s) => s.kind !== 'issued'),
		onreturn
	});
	return onreturn;
}

const submit = () => screen.getByRole('button', { name: /^Вернуть/ });
const status = () => screen.getByRole('combobox');
beforeEach(() => {
	orderHistory.mockReset();
});

it('во время возврата окно нельзя закрыть, после отказа видна причина', async () => {
	orderHistory.mockResolvedValue(previous);
	const pending = Promise.withResolvers<void>();
	const onreturn = show(vi.fn(() => pending.promise));
	await waitFor(() => expect(submit()).toBeEnabled());
	await fireEvent.click(submit());
	expect(onreturn).toHaveBeenCalledOnce();
	await userEvent.keyboard('{Escape}');
	expect(screen.getByRole('dialog')).toBeVisible();
	expect(status()).toBeDisabled();
	expect(screen.getByRole('button', { name: 'Отмена' })).toBeDisabled();
	pending.reject(new ApiError(403, 'forbidden', 'Нет права на возврат', null));
	expect(await screen.findByRole('alert')).toHaveTextContent('Нет права на возврат');
	expect(submit()).toBeEnabled();
});

it('Ctrl+Enter ждёт историю и возвращает в статус до выдачи', async () => {
	const read = Promise.withResolvers<typeof previous>();
	orderHistory.mockReturnValue(read.promise);
	const onreturn = show();
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(onreturn).not.toHaveBeenCalled();
	expect(submit()).toBeDisabled();
	expect(screen.getByText('Загрузка…')).toBeVisible();
	read.resolve(previous);
	await waitFor(() => expect(status()).toHaveTextContent('Готов'));
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(onreturn).toHaveBeenCalledExactlyOnceWith(3);
});

it('при ошибке истории выбирает первый доступный статус', async () => {
	orderHistory.mockRejectedValue(new Error());
	const onreturn = show();
	await waitFor(() => expect(status()).toHaveTextContent('Принят'));
	await fireEvent.click(submit());
	expect(onreturn).toHaveBeenCalledExactlyOnceWith(1);
});

it('ручной выбор разрешает возврат сразу и сохраняется после ответа истории', async () => {
	const read = Promise.withResolvers<typeof previous>();
	orderHistory.mockReturnValue(read.promise);
	const onreturn = show();
	Element.prototype.scrollIntoView ??= () => {};
	status().focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	await userEvent.click(options.find((o) => o.textContent?.trim() === 'Диагностика')!);
	expect(submit()).toBeEnabled();
	read.resolve(previous);
	await read.promise;
	await fireEvent.click(submit());
	expect(onreturn).toHaveBeenCalledExactlyOnceWith(2);
});
