import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import type { Order } from '$api/Order';
import { ApiError } from '#lib/api/client.js';
import * as devices from '#lib/api/devices.js';
import * as orders from '#lib/api/orders.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { createOrderEditor } from './editor.svelte.js';
import WarrantyDecision from './WarrantyDecision.svelte';

vi.mock('#lib/app/context.svelte.js', async () => {
	const { STATUSES } = await import('#lib/app/fixtures.test-helper.js');
	return {
		app: { can: () => true, statusById: (id: number) => STATUSES.find((s) => s.id === id) }
	};
});
afterEach(() => vi.restoreAllMocks());

const device = {
	device_id: 'd1',
	device_version: 1,
	related_order_id: 5,
	warranty_state: 'covered' as const,
	conclusion: 'Предварительное заключение'
};
const mine = 'Следов падения нет';
async function conflict(changes: Partial<Order>) {
	const initial = order(7, { device });
	const fresh = { ...initial, version: 2, ...changes };
	vi.spyOn(orders, 'getOrder').mockResolvedValue(fresh);
	const write = vi
		.spyOn(devices, 'decideWarranty')
		.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменился', null))
		.mockResolvedValueOnce({ ...fresh, version: 3 });
	const editor = createOrderEditor(initial, { api: orders });
	render(
		WarrantyDecision,
		{ order: initial, editor, readonly: false },
		{ wrapper: Tooltip.Provider }
	);
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить решение' }));
	const dialog = await screen.findByRole('dialog', { name: /Решение по гарантии/ });
	const text = within(dialog).getByRole('textbox', { name: /Заключение мастера/ });
	const save = within(dialog).getByRole('button', { name: /Сохранить решение/ });
	await fireEvent.input(text, { target: { value: mine } });
	await fireEvent.click(save);
	await waitFor(() => expect(save).not.toHaveAttribute('aria-busy', 'true'));
	expect(write).toHaveBeenCalledExactlyOnceWith(7, 1, { state: 'covered', conclusion: mine });
	expect(text).toHaveValue(mine);
	return { dialog, save, write, text };
}

it('сохраняет заключение с новой версией лишь после повторного нажатия', async () => {
	const { dialog, save, write } = await conflict({ need_call: true });
	expect(dialog).toHaveTextContent(/проверьте заказ/i);
	await fireEvent.click(save);
	await waitFor(() =>
		expect(write).toHaveBeenNthCalledWith(2, 7, 2, { state: 'covered', conclusion: mine })
	);
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

it('показывает заключение коллеги рядом с введённым текстом без автоматического повтора', async () => {
	const { dialog } = await conflict({
		device: { ...device, warranty_state: 'rejected', conclusion: 'Есть вмятина' }
	});
	expect(dialog).toHaveTextContent('Негарантийный случай');
	expect(dialog).toHaveTextContent('Есть вмятина');
});

it('после выдачи оставляет текст доступным для копирования и запрещает повтор', async () => {
	const { dialog, save, text } = await conflict({ status_id: 4, issued_at: '2026-12-10T12:15:36' });
	expect(dialog).toHaveTextContent(/заказ уже выдан/i);
	expect(save).toBeDisabled();
	expect(text).toBeEnabled();
});
