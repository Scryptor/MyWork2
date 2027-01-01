import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { DeviceHistory } from '$api/DeviceHistory';
import type { DevicePage } from '$api/DevicePage';
import type { DeviceSummary } from '$api/DeviceSummary';
import * as devices from '#lib/api/devices.js';
import { ApiError } from '#lib/api/client.js';
import { device } from '#lib/app/fixtures.test-helper.js';
import ClientDevices from './ClientDevices.svelte';

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

const card = (id: number) =>
	device({
		id: String(id).padStart(32, '0'),
		anchor_id: id,
		serial: '000' + id,
		serial_kind: 'sn',
		model: 'Аппарат ' + id,
		visit_count: 1
	});
const page = (items: DeviceSummary[], total = items.length) => ({ items, total });
function history(d: DeviceSummary): DeviceHistory {
	return {
		device: d,
		note: '',
		serial_matches: [],
		visits: [
			{
				order_id: d.anchor_id,
				received_at: d.received_at,
				issued_at: '2026-10-14T10:00:00',
				version: 4,
				status: 'Выдан',
				other_client: false,
				can_reference: true,
				warranty_until: '2027-01-11',
				related_order_id: null,
				warranty_state: null,
				details: {
					malfunction: 'Поломка ' + d.anchor_id,
					work_done: 'Замена',
					warranty: '90 дней',
					conclusion: '',
					price: 50000
				}
			}
		]
	};
}
const again = { name: 'Принять повторно' };
const search = () => screen.getByRole('searchbox', { name: 'Поиск по устройствам' });
const editQuery = (value: string) => fireEvent.input(search(), { target: { value } });
function show(canPick = true) {
	const onpick = vi.fn();
	const onopen = vi.fn();
	const onclose = vi.fn();
	const rendered = render(
		ClientDevices,
		{
			clientId: 7,
			onpick: canPick ? onpick : undefined,
			onopen,
			onclose
		},
		{ wrapper: Tooltip.Provider }
	);
	return { ...rendered, onopen, onclose, onpick };
}

it('добавляет страницу из 253 устройств и запрашивает историю выбранного аппарата в контексте клиента', async () => {
	const first = Array.from({ length: 20 }, (_, i) => card(253 - i));
	const read = vi
		.spyOn(devices, 'listDevices')
		.mockResolvedValueOnce(page(first, 253))
		.mockResolvedValue(page([card(233)], 253));
	const details = vi
		.spyOn(devices, 'deviceHistory')
		.mockImplementation(async (id) => history(card(id)));
	const { onpick, onclose } = show();
	await vi.advanceTimersByTimeAsync(0);
	const list = within(screen.getByRole('list', { name: 'Устройства клиента' }));
	expect(list.getAllByRole('listitem')).toHaveLength(20);
	expect(screen.getByText('Поломка 253')).toBeVisible();
	await fireEvent.click(screen.getByRole('button', { name: 'Ещё устройства' }));
	await vi.advanceTimersByTimeAsync(0);
	expect(read.mock.calls.map(([q]) => q)).toMatchObject([
		{ client_id: 7, offset: 0, limit: 20 },
		{ client_id: 7, offset: 20, limit: 20 }
	]);
	expect(list.getAllByRole('listitem')).toHaveLength(21);
	await fireEvent.click(list.getByRole('button', { name: /S\/N 000233/ }));
	await vi.advanceTimersByTimeAsync(0);
	expect(details.mock.calls.map(([id, scope]) => [id, scope])).toEqual([
		[253, { client_id: 7 }],
		[233, { client_id: 7 }]
	]);
	expect(screen.queryByText('Поломка 253')).toBeNull();
	expect(screen.getByText('Поломка 233')).toBeVisible();
	expect(screen.getByText(/Гарантия до 11.01.2027/)).toBeVisible();
	await fireEvent.click(screen.getByRole('button', again));
	expect(onpick).toHaveBeenCalledWith(card(233));
	expect(onclose).toHaveBeenCalledOnce();
});

it('открывает заказ с совпадающим номером отдельно от подтверждённых приёмов', async () => {
	const data = history(card(12));
	data.serial_matches = [
		{
			device_id: 'd2',
			order_id: 10,
			version: 1,
			received_at: data.device.received_at,
			device_type: 'Ноутбук',
			brand: 'Альфа',
			model: 'Про',
			serial: data.device.serial,
			malfunction: 'Гаснет экран',
			work_done: ''
		}
	];
	vi.spyOn(devices, 'listDevices').mockResolvedValue(page([data.device]));
	vi.spyOn(devices, 'deviceHistory').mockResolvedValue(data);
	const { onopen, onclose, onpick } = show();
	await vi.advanceTimersByTimeAsync(0);
	const matches = within(screen.getByRole('region', { name: /Совпадения по номеру/ }));
	expect(matches.getByText('Гаснет экран')).toBeVisible();
	expect(matches.queryByRole('button', { name: /Сверить/ })).toBeNull();
	await fireEvent.click(matches.getByRole('button', { name: '№ 10' }));
	expect(onopen).toHaveBeenCalledWith(10);
	expect(onclose).toHaveBeenCalledOnce();
	expect(onpick).not.toHaveBeenCalled();
});

it('при смене строки отменяет старую историю и не предлагает чужой заказ даже при повторе', async () => {
	const pending = Promise.withResolvers<DeviceHistory>();
	const fresh = history(card(9));
	fresh.visits.push({ ...history(card(88)).visits[0]!, other_client: true });
	vi.spyOn(devices, 'listDevices').mockResolvedValue(page([card(8), card(9)]));
	const details = vi
		.spyOn(devices, 'deviceHistory')
		.mockReturnValueOnce(pending.promise)
		.mockResolvedValue(fresh);
	const { onopen } = show(false);
	await vi.advanceTimersByTimeAsync(0);
	await fireEvent.click(screen.getByRole('button', { name: /Аппарат 9/ }));
	await vi.advanceTimersByTimeAsync(0);
	expect(details.mock.calls[0]![2]!.aborted).toBe(true);
	pending.resolve(history(card(8)));
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.queryByText('Поломка 8')).toBeNull();
	expect(screen.queryByText('Поломка 88')).toBeNull();
	expect(screen.queryByText('№ 88')).toBeNull();
	expect(screen.queryByRole('button', again)).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: '№ 9' }));
	expect(onopen).toHaveBeenCalledWith(9);
});

it.each([
	{ name: 'рост', total: 22, items: [card(2), card(1)] },
	{ name: 'удаление', total: 20, items: [] },
	{ name: 'повтор привязки', total: 21, items: [card(3)] },
	{ name: 'повтор устройства', total: 21, items: [{ ...card(1), id: card(22).id }] }
])(
	'изменение между страницами по 20 устройств — $name, перечитывает список с начала',
	async ({ total, items }) => {
		const previous = Array.from({ length: 20 }, (_, i) => card(22 - i));
		const moved = { ...card(1), id: previous[0]!.id };
		const next = Array.from({ length: 20 }, (_, i) => card(21 - i));
		const read = vi
			.spyOn(devices, 'listDevices')
			.mockResolvedValueOnce(page(previous, 21))
			.mockResolvedValueOnce(page(items, total))
			.mockResolvedValueOnce(page(next, 21))
			.mockResolvedValue(page([moved], 21));
		vi.spyOn(devices, 'deviceHistory').mockImplementation(async (id) =>
			history(id === 1 ? moved : card(id))
		);
		const { onpick } = show();
		const more = () => fireEvent.click(screen.getByRole('button', { name: 'Ещё устройства' }));
		await vi.advanceTimersByTimeAsync(0);
		expect(screen.getByText('Поломка 22')).toBeVisible();
		await more();
		await vi.advanceTimersByTimeAsync(0);
		expect(screen.queryByRole('alert')).toHaveTextContent('Обновите список');
		expect(screen.queryByText('Поломка 22')).toBeNull();
		expect(screen.queryByRole('button', again)).toBeNull();
		await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		await vi.advanceTimersByTimeAsync(0);
		await more();
		await vi.advanceTimersByTimeAsync(0);
		const list = within(screen.getByRole('list', { name: 'Устройства клиента' }));
		expect(list.getAllByRole('listitem')).toHaveLength(21);
		expect(list.queryByText(/Аппарат 22/)).toBeNull();
		expect(list.getByText(/Аппарат 2 ·/)).toBeVisible();
		expect(read.mock.calls.map(([q]) => q.offset)).toEqual([0, 20, 0, 20]);
		await fireEvent.click(list.getByRole('button', { name: /S\/N 0001 ·/ }));
		await vi.advanceTimersByTimeAsync(0);
		expect(screen.getByText('Поломка 1')).toBeVisible();
		await fireEvent.click(screen.getByRole('button', again));
		expect(onpick).toHaveBeenCalledWith(moved);
	}
);

it('не раскрывает номера чужого открытого заказа и основания гарантии, сохраняя предупреждение и статус', async () => {
	const shared = { ...card(9), open_order_id: 88 };
	const details = history(shared);
	details.visits[0]!.related_order_id = 84;
	details.visits[0]!.warranty_state = 'pending';
	for (const id of [88, 84]) {
		details.visits.push({ ...history(card(id)).visits[0]!, other_client: true });
	}
	const pending = Promise.withResolvers<DeviceHistory>();
	vi.spyOn(devices, 'listDevices').mockResolvedValue(page([shared]));
	vi.spyOn(devices, 'deviceHistory').mockReturnValue(pending.promise);
	const { onpick } = show();
	await vi.advanceTimersByTimeAsync(0);
	const dialog = screen.getByRole('dialog');
	expect(dialog).not.toHaveTextContent(/№ (88|84)/);
	expect(dialog).toHaveTextContent('Есть открытый заказ');
	pending.resolve(details);
	await vi.advanceTimersByTimeAsync(0);
	expect(dialog).not.toHaveTextContent(/№ (88|84)/);
	expect(screen.getAllByText('Есть открытый заказ')).toHaveLength(2);
	expect(dialog).toHaveTextContent('Проверка гарантии');
	await fireEvent.click(screen.getByRole('button', again));
	expect(onpick).toHaveBeenCalledWith(shared);
});

it('оставляет номера подтверждённых своих заказов в предупреждении и у основания', async () => {
	const shared = { ...card(9), open_order_id: 8 };
	const details = history(shared);
	details.visits[0]!.related_order_id = 7;
	details.visits.push(history(card(8)).visits[0]!, history(card(7)).visits[0]!);
	vi.spyOn(devices, 'listDevices').mockResolvedValue(page([shared]));
	vi.spyOn(devices, 'deviceHistory').mockResolvedValue(details);
	show();
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getAllByText('Открыт заказ № 8')).toHaveLength(2);
	expect(screen.getByText(/По заказу № 7/)).toBeVisible();
});

it.each(['перенос', 'другой клиент', 'новый приём', 'исправление номера'])(
	'не разрешает повтор при изменении привязки — %s',
	async (reason) => {
		vi.spyOn(devices, 'listDevices').mockResolvedValue(page([card(8)]));
		const changed = history(card(reason === 'перенос' ? 22 : 8));
		if (reason === 'другой клиент') changed.visits[0]!.other_client = true;
		if (reason === 'новый приём') {
			changed.device.anchor_id = 10;
			changed.visits.unshift(history(card(10)).visits[0]!);
		}
		if (reason === 'исправление номера') {
			changed.device.version++;
			changed.device.serial = 'SN-54321';
		}
		vi.spyOn(devices, 'deviceHistory')
			.mockResolvedValueOnce(changed)
			.mockResolvedValue(history(card(8)));
		const { rerender, onpick } = show();
		await vi.advanceTimersByTimeAsync(0);
		expect(screen.getByRole('alert')).toHaveTextContent('Обновите список');
		expect(screen.queryByText(/Поломка/)).toBeNull();
		expect(screen.queryByRole('button', again)).toBeNull();
		await fireEvent.click(screen.getByRole('button', { name: 'Обновить список' }));
		await vi.advanceTimersByTimeAsync(0);
		expect(screen.getByText('Поломка 8')).toBeVisible();
		expect(screen.getByRole('button', again)).toBeEnabled();
		await rerender({ locked: true });
		await vi.advanceTimersByTimeAsync(0);
		expect(screen.getByRole('button', again)).toBeDisabled();
		expect(onpick).not.toHaveBeenCalled();
	}
);

it('прокрутка запрашивает следующую страницу один раз и отменяет её при поиске', async () => {
	let intersect = () => {};
	vi.stubGlobal(
		'IntersectionObserver',
		class {
			constructor(private callback: (entries: { isIntersecting: boolean }[]) => void) {}
			observe() {
				intersect = () => this.callback([{ isIntersecting: true }]);
			}
			disconnect() {}
		}
	);
	const pending = Promise.withResolvers<DevicePage>();
	const read = vi
		.spyOn(devices, 'listDevices')
		.mockResolvedValueOnce(page([card(30)], 2))
		.mockReturnValueOnce(pending.promise)
		.mockResolvedValue(page([card(27)]));
	vi.spyOn(devices, 'deviceHistory').mockImplementation(async (id) => history(card(id)));
	show();
	await vi.advanceTimersByTimeAsync(0);
	intersect();
	intersect();
	await vi.advanceTimersByTimeAsync(0);
	expect(read).toHaveBeenCalledTimes(2);
	expect(read.mock.calls[1]![0]).toMatchObject({ offset: 1, client_id: 7 });
	await editQuery('00027');
	expect(read.mock.calls[1]![1]!.aborted).toBe(true);
	await vi.advanceTimersByTimeAsync(250);
	pending.resolve(page([card(29)], 2));
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getByText('Поломка 27')).toBeVisible();
	expect(screen.queryByText('Аппарат 29')).toBeNull();
});

it('не смешивает быстрые запросы и поздние ответы, пустой поиск скрывает повтор', async () => {
	const pending = Promise.withResolvers<DevicePage>();
	const read = vi
		.spyOn(devices, 'listDevices')
		.mockResolvedValueOnce(page([card(9)]))
		.mockReturnValueOnce(pending.promise)
		.mockResolvedValue(page([]));
	vi.spyOn(devices, 'deviceHistory').mockResolvedValue(history(card(9)));
	const { unmount } = show();
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getByRole('button', again)).toBeEnabled();
	await editQuery(' 00011 ');
	expect(screen.queryByRole('button', again)).toBeNull();
	await vi.advanceTimersByTimeAsync(249);
	expect(screen.queryByText('Устройства не найдены')).toBeNull();
	expect(read).toHaveBeenCalledOnce();
	await vi.advanceTimersByTimeAsync(1);
	expect(screen.queryByText('Устройства не найдены')).toBeNull();
	expect(read.mock.calls[1]![0]).toMatchObject({ client_id: 7, q: '00011', offset: 0 });
	await editQuery('№ 12');
	expect(read.mock.calls[1]![1]!.aborted).toBe(true);
	expect(screen.queryByText('Устройства не найдены')).toBeNull();
	await vi.advanceTimersByTimeAsync(250);
	expect(read.mock.calls[2]![0]).toMatchObject({ client_id: 7, q: '№ 12', offset: 0 });
	pending.resolve(page([card(11)]));
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getByText('Устройства не найдены')).toBeVisible();
	expect(screen.queryByText('Аппарат 11')).toBeNull();
	expect(screen.queryByRole('button', again)).toBeNull();
	expect(screen.getByRole('button', { name: 'Закрыть список устройств' })).toBeEnabled();
	await editQuery('Приостановлен');
	unmount();
	await vi.advanceTimersByTimeAsync(250);
	expect(read).toHaveBeenCalledTimes(3);
});

it('повторяет загрузку с тем же клиентом после ошибок списка и истории и отменяет запрос при закрытии', async () => {
	const failure = new ApiError(403, 'forbidden', 'Нет доступа', null);
	const read = vi
		.spyOn(devices, 'listDevices')
		.mockRejectedValueOnce(failure)
		.mockResolvedValue(page([card(8)]));
	const details = vi
		.spyOn(devices, 'deviceHistory')
		.mockRejectedValueOnce(failure)
		.mockReturnValue(new Promise(() => {}));
	const { unmount } = show();
	await vi.advanceTimersByTimeAsync(0);
	for (let i = 0; i < 2; i++) {
		expect(screen.getByRole('alert')).toHaveTextContent('Нет доступа');
		expect(screen.queryByRole('button', again)).toBeNull();
		await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		await vi.advanceTimersByTimeAsync(0);
	}
	expect(read.mock.calls.map(([q]) => q.client_id)).toEqual([7, 7]);
	expect(details.mock.calls.map(([, q]) => q?.client_id)).toEqual([7, 7]);
	unmount();
	expect(details.mock.calls[1]![2]!.aborted).toBe(true);
});
