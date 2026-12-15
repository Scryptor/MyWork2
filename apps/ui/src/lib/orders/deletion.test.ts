import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { ServerInfo } from '$api/ServerInfo';
import { ApiError } from '#lib/api/client.js';
import { app } from '#lib/app/context.svelte.js';
import { item, order, user } from '#lib/app/fixtures.test-helper.js';
import { resetSession } from '#lib/app/session-reset.js';
import DeleteOrderDialog from './DeleteOrderDialog.svelte';
import { canDeleteOrder, prepareSelectedDelete } from './deletion.js';
import { onOrderChanged, onOrderPaid } from './events.js';
import { payment, settlement, sums } from './payments.test-helper.js';

const request = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/client.js', async (original) => ({
	...(await original<typeof import('#lib/api/client.js')>()),
	request
}));

beforeEach(() => {
	app.set({
		server: {} as ServerInfo,
		me: user({ permissions: ['orders_delete'] }),
		statuses: [],
		points: [],
		settings: {} as AppSettings
	});
	request.mockReset();
});

it('права удаления достаточно, но нельзя удалить выкуп или уже удалённый заказ', () => {
	expect(canDeleteOrder(item(1))).toBe(true);
	expect(canDeleteOrder(item(2, { settlement: settlement('buyout') }))).toBe(false);
	expect(canDeleteOrder(item(3, { deleted_at: '2026-12-01T10:00:00' }))).toBe(false);
});

function server() {
	const state = { payments: sums(payment), remove: vi.fn(), unavailable: false };
	request.mockImplementation(async (method: string, path: string, options) => {
		if (method === 'DELETE') return state.remove(path, options.query);
		if (path === '/orders/1/payments') return state.payments;
		if (path === '/orders/2/payments') return sums();
		if (path.endsWith('/parts')) {
			if (state.unavailable) throw new ApiError(0, 'network', 'Нет связи', null);
			return { parts: [], total: 0 };
		}
		return order(Number(path.split('/').at(-1)));
	});
	return state;
}

it('при смене платежа на ту же сумму удаляет только неизменённый заказ', async () => {
	const state = server();
	const shown = await prepareSelectedDelete([item(1), item(2)], () => true);
	state.payments = sums({ ...payment, id: 9 });
	const result = await shown.confirm();
	expect(result.failed.map((f) => f.id)).toEqual([1]);
	expect(result.done.map((o) => o.id)).toEqual([2]);
	expect(state.remove).toHaveBeenCalledExactlyOnceWith('/orders/2', {
		version: 1,
		expected_paid: 0,
		expected_part_ids: []
	});
});

it('при ошибке чтения запчастей не разрешает подтвердить удаление', async () => {
	const state = server();
	state.unavailable = true;
	await expect(prepareSelectedDelete([item(1)], () => true)).rejects.toThrow('Нет связи');
	expect(state.remove).not.toHaveBeenCalled();
});

it('после отказа сервера не повторяет удаление с новой версией', async () => {
	const state = server();
	const shown = await prepareSelectedDelete([item(1), item(2)], () => true);
	state.remove.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Конфликт', null));
	const result = await shown.confirm();
	expect(result.failed.map((f) => f.id)).toEqual([1]);
	expect(state.remove.mock.calls.map(([path]) => path)).toEqual(['/orders/1', '/orders/2']);
});

it('не публикует платежи в новом сеансе при запоздалом ответе', async () => {
	server();
	const listener = vi.fn();
	const stop = onOrderPaid(listener);
	try {
		const loading = prepareSelectedDelete([item(1)], () => true);
		resetSession();
		await expect(loading).rejects.toThrow();
		expect(listener).not.toHaveBeenCalled();
	} finally {
		stop();
	}
});

it('после закрытия окна не меняет новое выделение и не продолжает удаление', async () => {
	const state = server();
	const pending = Promise.withResolvers<void>();
	state.remove.mockReturnValueOnce(pending.promise);
	const items = [item(1), item(2)];
	const onresult = vi.fn();
	const { unmount } = render(DeleteOrderDialog, {
		open: true,
		items,
		prepare: (current: () => boolean) => prepareSelectedDelete(items, current),
		onresult
	});
	const confirm = screen.getByRole('button', { name: 'Удалить 2 заказа' });
	await waitFor(() => expect(confirm).toBeEnabled());
	await userEvent.click(confirm);
	await waitFor(() => expect(state.remove).toHaveBeenCalledTimes(1));
	unmount();
	const listener = vi.fn();
	const stop = onOrderChanged(listener);
	try {
		pending.resolve();
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(onresult).not.toHaveBeenCalled();
		expect(listener).not.toHaveBeenCalled();
	} finally {
		stop();
	}
	expect(state.remove).toHaveBeenCalledTimes(1);
});
