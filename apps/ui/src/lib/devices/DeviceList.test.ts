import { fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Tooltip } from 'bits-ui';
import type { DevicePage } from '$api/DevicePage';
import { device } from '#lib/app/fixtures.test-helper.js';
import * as devices from '#lib/api/devices.js';
import DeviceList from './DeviceList.svelte';

beforeEach(() => {
	vi.useFakeTimers();
});
afterEach(() => {
	vi.useRealTimers();
	vi.restoreAllMocks();
});

const empty = { items: [], total: 0 };
const found = { items: [device()], total: 1 };
const none = 'Других устройств не найдено';

it('показывает короткий список с типом номера и открывает полный только для текущего клиента', async () => {
	const read = vi
		.spyOn(devices, 'listDevices')
		.mockResolvedValueOnce({ items: [device({ serial: '00180', serial_kind: 'sn' })], total: 253 })
		.mockResolvedValue(empty);
	const { rerender } = render(
		DeviceList,
		{
			title: 'Устройства клиента',
			clientId: 7,
			onopen: vi.fn(),
			onopenorder: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	await vi.advanceTimersByTimeAsync(0);
	expect(read.mock.calls[0]![0]).toMatchObject({ client_id: 7, limit: 5 });
	expect(screen.getByRole('button', { name: /S\/N 00180/ })).toBeVisible();
	const all = screen.getByRole('button', { name: /Все устройства/ });
	expect(all).toHaveTextContent('253');
	await fireEvent.click(all);
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getByRole('dialog', { name: 'Все устройства' })).toBeVisible();
	expect(read.mock.calls[1]![0]).toMatchObject({ client_id: 7, offset: 0 });
	await rerender({ clientId: 8 });
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(screen.queryByText(/00180/)).toBeNull();
	expect(screen.getByRole('button', { name: /Все устройства/ })).toBeEnabled();
});

it('в клиентской выдаче указывает только подтверждённые номера, сохраняя предупреждения без догрузки историй', async () => {
	const read = vi.spyOn(devices, 'deviceHistory');
	const first = device({
		anchor_id: 18,
		open_order_id: 88,
		active_warranties: [{ order_id: 18, until: '2027-03-20' }]
	});
	const second = device({
		id: 'second',
		anchor_id: 19,
		open_order_id: 19,
		active_warranties: [{ order_id: 84, until: '2027-06-11' }]
	});
	vi.spyOn(devices, 'listDevices').mockResolvedValue({ items: [first, second], total: 2 });
	show();
	await vi.advanceTimersByTimeAsync(250);
	const list = screen.getByRole('list');
	expect(list).not.toHaveTextContent(/№ (88|84)/);
	expect(list).toHaveTextContent('Есть открытый заказ');
	expect(list).toHaveTextContent('Открыт заказ № 19');
	expect(list).toHaveTextContent('№ 18 · на гарантии до 20.03.2027');
	expect(list).toHaveTextContent(/гарантии до 11.06.2027/i);
	expect(read).not.toHaveBeenCalled();
});

it.each([
	{ name: 'рост', total: 7, ids: [6, 7] },
	{ name: 'удаление', total: 5, ids: [] },
	{ name: 'перестановка', total: 6, ids: [5] }
])('изменение между страницами по пять устройств — $name', async ({ total, ids }) => {
	const card = (anchor_id: number) => device({ anchor_id, id: String(anchor_id) });
	const read = vi
		.spyOn(devices, 'listDevices')
		.mockResolvedValueOnce({ items: [1, 2, 3, 4, 5].map(card), total: 6 })
		.mockResolvedValueOnce({ items: ids.map(card), total })
		.mockResolvedValue({ items: [card(8)], total: 1 });
	show();
	await vi.advanceTimersByTimeAsync(250);
	await fireEvent.click(screen.getByRole('button', { name: 'Ещё устройства' }));
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.queryByRole('alert')).toHaveTextContent('Обновите список');
	expect(screen.queryByRole('list')).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	await vi.advanceTimersByTimeAsync(0);
	expect(read.mock.calls.map(([q]) => [q.offset, q.limit])).toEqual([
		[0, 5],
		[5, 5],
		[0, 5]
	]);
	expect(screen.getByRole('list')).toHaveTextContent('№ 8');
});

it('не разрешает выбрать старое совпадение, пока ищет изменённый номер', async () => {
	const next = Promise.withResolvers<DevicePage>();
	vi.spyOn(devices, 'listDevices').mockResolvedValueOnce(found).mockReturnValue(next.promise);
	const { rerender } = show();
	await vi.advanceTimersByTimeAsync(250);
	const before = screen.getByRole('button', { name: /Модель А/ });
	expect(before).toBeEnabled();
	await rerender({ query: '56789' });
	expect(before).toBeDisabled();
	await vi.advanceTimersByTimeAsync(250);
	expect(before).toBeDisabled();
	next.resolve(found);
	await vi.advanceTimersByTimeAsync(0);
	expect(before).toBeEnabled();
});

function show() {
	return render(
		DeviceList,
		{
			title: 'История',
			clientId: 7,
			query: '123',
			serialOnly: true,
			onopen: vi.fn(),
			showEmpty: true
		},
		{ wrapper: Tooltip.Provider }
	);
}

it('не сообщает об отсутствии устройств до ответа на текущий запрос', async () => {
	const next = Promise.withResolvers<DevicePage>();
	const read = vi
		.spyOn(devices, 'listDevices')
		.mockResolvedValueOnce(empty)
		.mockReturnValue(next.promise);
	const { rerender } = show();
	expect(screen.queryByText(none)).toBeNull();
	expect(screen.getByRole('status')).toBeVisible();
	await vi.advanceTimersByTimeAsync(250);
	expect(screen.getByText(none)).toBeVisible();
	await rerender({ query: '1234' });
	expect(screen.queryByText(none)).toBeNull();
	await vi.advanceTimersByTimeAsync(250);
	expect(read).toHaveBeenCalledTimes(2);
	expect(screen.queryByText(none)).toBeNull();
	next.resolve(empty);
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getByText(none)).toBeVisible();
});

it('сохраняет карточки, пока идёт следующий поиск', async () => {
	const next = Promise.withResolvers<DevicePage>();
	vi.spyOn(devices, 'listDevices').mockResolvedValueOnce(found).mockReturnValue(next.promise);
	const { rerender } = show();
	await vi.advanceTimersByTimeAsync(250);
	expect(screen.getByText(/Модель А/)).toBeVisible();
	await rerender({ query: '1234' });
	expect(screen.getByText(/Модель А/)).toBeVisible();
	await vi.advanceTimersByTimeAsync(250);
	expect(screen.getByText(/Модель А/)).toBeVisible();
	next.resolve(empty);
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.queryByText(/Модель А/)).toBeNull();
});

it.each([{ clientId: 8 }, { serialOnly: false }])(
	'при смене области поиска %j прежние устройства исчезают сразу',
	async (change) => {
		vi.spyOn(devices, 'listDevices').mockResolvedValue(found);
		const { rerender } = show();
		await vi.advanceTimersByTimeAsync(250);
		expect(screen.getByText(/Модель А/)).toBeVisible();
		await rerender(change);
		expect(screen.queryByText(/Модель А/)).toBeNull();
	}
);

it('повтор после ошибки отправляет тот же запрос', async () => {
	const read = vi
		.spyOn(devices, 'listDevices')
		.mockRejectedValueOnce(new Error())
		.mockResolvedValue(found);
	show();
	await vi.advanceTimersByTimeAsync(250);
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(read).toHaveBeenCalledTimes(2);
	for (const [query] of read.mock.calls)
		expect(query).toEqual({ q: '123', client_id: 7, serial_only: true, limit: 5, offset: 0 });
	expect(screen.getByText(/Модель А/)).toBeVisible();
});

it('совпадение аппарата с другой привязкой между страницами требует обновить короткий список', async () => {
	const moved = device({ anchor_id: 3, model: 'Перенесённый' });
	vi.spyOn(devices, 'listDevices')
		.mockResolvedValueOnce({ ...found, total: 2 })
		.mockResolvedValueOnce({ items: [moved], total: 2 })
		.mockResolvedValue({ items: [moved], total: 1 });
	const onpick = vi.fn();
	render(
		DeviceList,
		{ title: 'История', clientId: 7, onopen: vi.fn(), onpick },
		{ wrapper: Tooltip.Provider }
	);
	await vi.advanceTimersByTimeAsync(0);
	await fireEvent.click(screen.getByRole('button', { name: 'Ещё устройства' }));
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getByRole('alert')).toHaveTextContent('Обновите список');
	expect(screen.queryByText(/Модель А/)).toBeNull();
	expect(screen.queryByRole('button', { name: 'Выбрать это устройство' })).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	await vi.advanceTimersByTimeAsync(0);
	await fireEvent.click(screen.getByRole('button', { name: 'Выбрать это устройство' }));
	expect(onpick).toHaveBeenCalledWith(moved);
});

it('отменяет предыдущий поиск при отправке нового и последний при закрытии', async () => {
	const read = vi.spyOn(devices, 'listDevices').mockReturnValue(new Promise(() => {}));
	const { rerender, unmount } = show();
	await vi.advanceTimersByTimeAsync(250);
	await rerender({ query: '1234' });
	await vi.advanceTimersByTimeAsync(250);
	expect(read.mock.calls[0]![1]?.aborted).toBe(true);
	expect(read.mock.calls[1]![1]?.aborted).toBe(false);
	unmount();
	expect(read.mock.calls[1]![1]?.aborted).toBe(true);
});
