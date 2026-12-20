import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import type { DeviceHistory } from '$api/DeviceHistory';
import { ApiError } from '#lib/api/client.js';
import * as devices from '#lib/api/devices.js';
import * as orders from '#lib/api/orders.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { createOrderEditor } from '#lib/orders/editor.svelte.js';
import DeviceHistoryDialog from './DeviceHistoryDialog.svelte';

vi.mock('#lib/app/context.svelte.js', () => ({ app: { can: () => true } }));
vi.mock('#lib/intake/intake.svelte.js', () => ({ intake: {} }));
afterEach(() => vi.restoreAllMocks());

function history(version: number, note: string): DeviceHistory {
	const { received_at, device_type, brand, model, color, serial } = order(7);
	return {
		device: {
			id: 'd1',
			version,
			anchor_id: 7,
			visit_count: 1,
			received_at,
			device_type,
			brand,
			model,
			color,
			serial,
			previous_serials: [],
			open_order_id: 7,
			active_warranties: []
		},
		note,
		visits: [
			{
				order_id: 7,
				version,
				received_at,
				issued_at: null,
				status: 'Принят',
				other_client: false,
				can_reference: true,
				warranty_until: null,
				related_order_id: null,
				warranty_state: null,
				details: null
			}
		]
	};
}

it.each(['Прежняя заметка', 'Изменено коллегой'])(
	'повтор после отказа сохраняет черновик заметки, сервер вернул «%s»',
	async (note) => {
		const mine = 'Проверить шлейф';
		const read = vi
			.spyOn(devices, 'deviceHistory')
			.mockResolvedValueOnce(history(1, 'Прежняя заметка'))
			.mockResolvedValueOnce(history(2, note))
			.mockResolvedValue(history(3, mine));
		vi.spyOn(orders, 'getOrder').mockResolvedValue(order(7, { version: 2 }));
		const write = vi
			.spyOn(devices, 'changeDevice')
			.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Карточка изменилась', null))
			.mockResolvedValue(order(7, { version: 3 }));
		const editor = createOrderEditor(order(7), { api: orders });
		render(DeviceHistoryDialog, { source: { id: 7, editor } }, { wrapper: Tooltip.Provider });
		await fireEvent.click(await screen.findByRole('button', { name: 'Изменить заметку' }));
		const input = () => screen.getByRole('textbox', { name: 'Заметка об устройстве' });
		const save = () => screen.getByRole('button', { name: 'Сохранить заметку' });
		await fireEvent.input(input(), { target: { value: mine } });
		await fireEvent.click(save());
		await fireEvent.click(await screen.findByRole('button', { name: 'Повторить' }));
		await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
		await waitFor(() => expect(input()).toBeEnabled());
		expect(input()).toHaveValue(mine);
		if (note === 'Изменено коллегой')
			expect(screen.getByText(/На другом рабочем месте заметку изменили/)).toHaveTextContent(note);
		else expect(screen.queryByText(/На другом рабочем месте заметку изменили/)).toBeNull();
		expect(write).toHaveBeenCalledOnce();
		await fireEvent.click(save());
		await waitFor(() =>
			expect(write).toHaveBeenNthCalledWith(2, 7, 2, {
				device_id: 'd1',
				device_version: 2,
				action: { kind: 'note', text: mine }
			})
		);
		expect(await screen.findByRole('button', { name: 'Изменить заметку' })).toBeVisible();
	}
);
