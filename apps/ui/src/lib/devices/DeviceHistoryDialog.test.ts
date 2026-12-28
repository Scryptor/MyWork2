import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import type { DeviceHistory } from '$api/DeviceHistory';
import { ApiError } from '#lib/api/client.js';
import * as devices from '#lib/api/devices.js';
import * as orders from '#lib/api/orders.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { createOrderEditor } from '#lib/orders/editor.svelte.js';
import DeviceHistoryDialog from './DeviceHistoryDialog.svelte';
import { deviceWindow } from './history.svelte.js';

vi.mock('#lib/app/context.svelte.js', () => ({ app: { can: () => true } }));
vi.mock('#lib/intake/intake.svelte.js', () => ({ intake: {} }));
afterEach(() => {
	vi.restoreAllMocks();
	deviceWindow.close();
});

it('показывает выбранный тип отдельно от номера и не открывает чужое обращение', async () => {
	const data = history(1, '');
	data.device.serial_kind = 'sn';
	data.device.serial = '001234';
	data.visits.push({
		...data.visits[0]!,
		order_id: 88,
		other_client: true,
		details: {
			malfunction: 'Чужое описание',
			work_done: '',
			conclusion: '',
			price: null,
			warranty: ''
		}
	});
	vi.spyOn(devices, 'deviceHistory').mockResolvedValue(data);
	render(DeviceHistoryDialog, { source: { id: 7, clientId: 9 } }, { wrapper: Tooltip.Provider });
	expect(await screen.findByText(/S\/N 001234/)).toBeVisible();
	expect(screen.getByText('№ 88')).toBeVisible();
	expect(screen.queryByRole('button', { name: '№ 88' })).toBeNull();
	expect(screen.queryByText('Чужое описание')).toBeNull();
});

it('Escape прерывает чтение истории после закрытия окна', async () => {
	const read = vi.spyOn(devices, 'deviceHistory').mockReturnValue(new Promise(() => {}));
	const source = { id: 7 };
	deviceWindow.open(source);
	const { unmount } = render(DeviceHistoryDialog, { source }, { wrapper: Tooltip.Provider });
	await waitFor(() => expect(read).toHaveBeenCalledOnce());
	const signal = read.mock.calls[0]![2]!;
	expect(signal.aborted).toBe(false);
	await userEvent.keyboard('{Escape}');
	expect(deviceWindow.source).toBeNull();
	unmount();
	expect(signal.aborted).toBe(true);
});

it('Escape ждёт записи, но не следующего чтения истории', async () => {
	const read = vi
		.spyOn(devices, 'deviceHistory')
		.mockResolvedValueOnce(history(1, ''))
		.mockReturnValue(new Promise(() => {}));
	const pending = Promise.withResolvers<ReturnType<typeof order>>();
	const write = vi.spyOn(devices, 'changeDevice').mockReturnValue(pending.promise);
	const source = { id: 7, editor: createOrderEditor(order(7), { api: orders }) };
	deviceWindow.open(source);
	render(DeviceHistoryDialog, { source }, { wrapper: Tooltip.Provider });
	await fireEvent.click(await screen.findByRole('button', { name: 'Изменить заметку' }));
	await fireEvent.input(screen.getByRole('textbox', { name: 'Заметка об устройстве' }), {
		target: { value: 'Замена кнопки' }
	});
	await fireEvent.click(screen.getByRole('button', { name: 'Сохранить заметку' }));
	await waitFor(() => expect(write).toHaveBeenCalledOnce());
	await userEvent.keyboard('{Escape}');
	expect(deviceWindow.source).toBe(source);
	pending.resolve(order(7, { version: 2 }));
	await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
	await userEvent.keyboard('{Escape}');
	expect(deviceWindow.source).toBeNull();
});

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
			serial_kind: null,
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
