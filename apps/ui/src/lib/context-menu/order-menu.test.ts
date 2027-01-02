import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { Client } from '$api/Client';
import type { DeviceHistory } from '$api/DeviceHistory';
import type { OrderPage } from '$api/OrderPage';
import type { ServerInfo } from '$api/ServerInfo';
import { goto } from '$app/navigation';
import { ApiError } from '#lib/api/client.js';
import * as clientApi from '#lib/api/client.js';
import * as api from '#lib/api/context-menus.js';
import { getClient } from '#lib/api/clients.js';
import { deviceHistory } from '#lib/api/devices.js';
import { listOrders } from '#lib/api/orders.js';
import { app } from '#lib/app/context.svelte.js';
import {
	client,
	clientListItem,
	device,
	item,
	STATUSES,
	user
} from '#lib/app/fixtures.test-helper.js';
import { resetSession } from '#lib/app/session-reset.js';
import { intake } from '#lib/intake/intake.svelte.js';
import { orderPanel } from '#lib/orders/panel.svelte.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { menuClipboard } from './clipboard.svelte.js';
import { clientMenu } from './client-actions.js';
import { orderMenu } from './order-menu.js';
import { menuPreferences } from './preferences.svelte.js';
import { menuRuntime, rowMenu } from './runtime.svelte.js';

vi.mock('#lib/api/clients.js', () => ({ getClient: vi.fn() }));
vi.mock('#lib/api/devices.js', () => ({ deviceHistory: vi.fn() }));
vi.mock('#lib/api/orders.js', () => ({ listOrders: vi.fn() }));
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));

const phones = [
	{ phone: '79000000011', country: 'RU', note: 'основной' },
	{ phone: '212131', country: 'none', note: 'офис' }
];
const order = item(7, { client_id: 43, client_phone: '79000000011', client_phone_country: 'RU' });
const options = {
	masters: [],
	pointName: () => '',
	neighbors: () => [order.id],
	refresh: vi.fn(),
	locked: () => false
};
const writeText = vi.fn<(digits: string) => Promise<void>>();
const grid = document.createElement('div');
let binding: ReturnType<typeof rowMenu>;
beforeEach(() => {
	app.set({
		server: {} as ServerInfo,
		me: user({ permissions: [] }),
		statuses: STATUSES,
		points: [],
		settings: {} as AppSettings
	});
	writeText.mockReset().mockResolvedValue();
	vi.stubGlobal('navigator', { clipboard: { writeText } });
	vi.mocked(getClient).mockReset().mockResolvedValue(client(43, { phones }));
	vi.mocked(listOrders).mockReset();
	vi.mocked(deviceHistory).mockReset();
	document.body.append(grid);
	binding = rowMenu(grid, () => orderMenu(order, 'phone', options));
});
afterEach(() => {
	binding.destroy();
	grid.remove();
	resetSession();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
});

function choose(label: string, command?: string) {
	grid.dispatchEvent(new MouseEvent('contextmenu', { cancelable: true }));
	const menu = menuRuntime.current!;
	const top = menu.items.find((i) => i.label === label);
	const entry = command ? top?.children?.find((i) => i.label === command) : top;
	expect(entry).toBeDefined();
	expect(getClient).not.toHaveBeenCalled();
	return menuRuntime.select(menu, entry!);
}

it.each(['ответ', 'смена строки', 'ошибка после удаления'])(
	'«Последний заказ» открывает панель только для актуальной строки — %s',
	async (outcome) => {
		const last = vi.fn();
		const pending = Promise.withResolvers<OrderPage>();
		vi.mocked(listOrders).mockReturnValueOnce(pending.promise);
		binding.update(() =>
			clientMenu(clientListItem(43, { orders_count: 1 }), {
				open: vi.fn(),
				devices: vi.fn(),
				last,
				similar: vi.fn()
			})
		);
		const selected = choose('Последний заказ');
		if (outcome === 'смена строки')
			grid.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
		if (outcome === 'ошибка после удаления') {
			grid.remove();
			pending.reject(new Error('Запрос отклонён'));
		} else pending.resolve({ items: [order], total: 1 });
		await selected;
		if (outcome === 'ответ') expect(last).toHaveBeenCalledExactlyOnceWith(7);
		else expect(last).not.toHaveBeenCalled();
		expect(toast.items).toHaveLength(0);
		expect(listOrders).toHaveBeenCalledExactlyOnceWith(
			{ client_id: 43, sort: 'received_at', descending: true, limit: 1 },
			expect.any(AbortSignal)
		);
		if (outcome === 'смена строки')
			expect(vi.mocked(listOrders).mock.calls[0]![1]?.aborted).toBe(true);
	}
);

it.each(['ответ', 'переход', 'другая строка'])(
	'«Принять повторно» открывает приём только для актуального заказа — %s',
	async (outcome) => {
		app.me.permissions.push('orders_create');
		const pending = Promise.withResolvers<DeviceHistory>();
		vi.mocked(deviceHistory).mockReturnValueOnce(pending.promise);
		binding.update(() => orderMenu({ ...order, status_id: 4 }, 'device', options));
		const selected = choose('Принять повторно…');
		if (outcome === 'переход') menuRuntime.reset();
		if (outcome === 'другая строка')
			grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
		pending.resolve({ device: device(), visits: [], note: '', serial_matches: [] });
		await selected;
		if (outcome === 'ответ') {
			expect(intake.isOpen).toBe(true);
			expect(intake.prefill).toEqual({ clientId: 43, device: device() });
		} else expect(intake.isOpen).toBe(false);
		expect(deviceHistory).toHaveBeenCalledExactlyOnceWith(
			7,
			{ client_id: 43 },
			expect.any(AbortSignal)
		);
		expect(vi.mocked(deviceHistory).mock.calls[0]![2]?.aborted).toBe(outcome !== 'ответ');
	}
);

it.each(['заказ', 'клиент'])(
	'не подменяет отсутствующее поле пустым значением из карточки клиента — %s',
	async (source) => {
		app.me.permissions.push('clients_view');
		const old = { ...order };
		Reflect.deleteProperty(old, 'details');
		const row =
			source === 'заказ'
				? orderMenu(old, 'phone', options)
				: clientMenu(clientListItem(43), {
						open: vi.fn(),
						devices: vi.fn(),
						last: vi.fn(),
						similar: vi.fn()
					});
		const card = client(43, { address: '' });
		const signal = new AbortController().signal;
		vi.mocked(getClient).mockResolvedValue(card);
		await expect(row.loadFields!(['клиент.адрес'], signal)).resolves.toMatchObject({
			'клиент.адрес': ''
		});
		card.address = null;
		await expect(row.loadFields!(['клиент.адрес'], signal)).rejects.toThrow('Поле недоступно');
		Reflect.deleteProperty(card, 'address');
		await expect(row.loadFields!(['клиент.адрес'], signal)).rejects.toThrow('Поле недоступно');
	}
);

it.each(['Садовая', null])('контакты берутся из одной карточки, адрес %s', async (address) => {
	binding.update(() =>
		clientMenu(clientListItem(43, { full_name: 'Прежнее имя', phones }), {
			open: vi.fn(),
			devices: vi.fn(),
			last: vi.fn(),
			similar: vi.fn()
		})
	);
	vi.mocked(getClient).mockResolvedValueOnce(
		client(43, { full_name: 'Новое имя', phones: phones.slice(1), address })
	);
	await choose('Скопировать контакты');
	if (address === null) {
		expect(writeText).not.toHaveBeenCalled();
		expect(toast.items.at(-1)?.tone).toBe('danger');
	} else {
		expect(writeText).toHaveBeenCalledExactlyOnceWith('Новое имя\n212131 · офис\nСадовая');
	}
});

it.each([true, false])(
	'без входа сверяет маршрут ссылки с локальным описанием API — %s',
	async (supported) => {
		const paths = supported ? { '/api/v1/orders/{id}/status-link': { get: {} } } : {};
		const read = vi.spyOn(clientApi, 'request').mockResolvedValueOnce({ paths });
		const signal = new AbortController().signal;
		await expect(api.localStatusLinksSupported(signal)).resolves.toBe(supported);
		expect(read).toHaveBeenCalledExactlyOnceWith('GET', '/openapi.json', { signal });
	}
);

it('на старом сервере с адресом публикации скрывает и ссылку, и подстановку для шаблона', async () => {
	app.settings.status_url = 'https://example.test';
	vi.spyOn(api, 'getMenuPreferences').mockRejectedValueOnce(
		new ApiError(404, 'not_found', '', null)
	);
	await menuPreferences.load(1);
	const row = orderMenu(order, 'status', options);
	expect(row.commands.statusLink).toBeFalsy();
	expect(row.lazy).not.toContain('заказ.ссылка_статуса');
});

it.each([true, false])(
	'ссылку можно скопировать только пока строка на месте — %s',
	async (stays) => {
		app.settings.status_url = 'https://example.test';
		vi.spyOn(api, 'getMenuPreferences').mockResolvedValueOnce({ version: 0, document: '' });
		await menuPreferences.load(1);
		let present = true;
		binding.update(() => ({ ...orderMenu(order, 'status', options), valid: () => present }));
		const link = Promise.withResolvers<{ url: string }>();
		const getLink = vi.spyOn(api, 'getOrderStatusLink').mockReturnValueOnce(link.promise);
		const copying = choose('Скопировать', 'Скопировать ссылку на статус');
		expect(getLink).toHaveBeenCalledExactlyOnceWith(7, expect.any(AbortSignal));
		present = stays;
		link.resolve({ url: 'https://example.test/test' });
		await copying;
		if (stays) expect(writeText).toHaveBeenCalledExactlyOnceWith('https://example.test/test');
		else expect(writeText).not.toHaveBeenCalled();
	}
);

it('полная карточка ждёт сохранения панели и не открывается при отказе', async () => {
	await orderPanel.open(order.id);
	const saving = Promise.withResolvers<boolean>();
	const off = orderPanel.guard(() => saving.promise);
	vi.mocked(goto).mockClear();
	const opening = choose('Открыть полную карточку');
	expect(goto).not.toHaveBeenCalled();
	saving.resolve(false);
	await opening;
	off();
	expect(goto).not.toHaveBeenCalled();
	expect(orderPanel.id).toBe(order.id);
	await choose('Открыть полную карточку');
	expect(orderPanel.id).toBeNull();
	expect(goto).toHaveBeenCalledWith(expect.stringContaining('orders/7'));
});

it('переход по модели подписан как поиск по названию и передаёт название в строку поиска', async () => {
	binding.update(() => orderMenu({ ...order, model: 'M42' }, 'model', options));
	await choose('Поиск по названию модели');
	expect(goto).toHaveBeenCalledWith(expect.stringContaining('q=M42'));
});

it.each(['заказ', 'клиент'])(
	'не подставляет чужую карточку в шаблон из списка «%s»',
	async (source) => {
		vi.mocked(getClient).mockResolvedValueOnce(client(44, { phones, note: 'Другая запись' }));
		const row =
			source === 'заказ'
				? orderMenu(order, 'phone', options)
				: clientMenu(clientListItem(43), {
						open: vi.fn(),
						devices: vi.fn(),
						last: vi.fn(),
						similar: vi.fn()
					});
		const key = source === 'заказ' ? 'клиент.телефоны' : 'клиент.заметка';
		const signal = new AbortController().signal;
		await expect(row.loadFields!([key], signal)).rejects.toThrow('Клиент изменился');
		expect(getClient).toHaveBeenCalledExactlyOnceWith(43, signal);
	}
);

it.each([
	['Скопировать', 'Скопировать телефон'],
	['Клиент', 'Позвонить']
])('меню заказа → %s → %s загружает номера только после выбора команды', async (group, command) => {
	const assign = vi.fn();
	vi.stubGlobal('window', { getSelection: () => null, location: { assign } });
	await choose(group, command);
	expect(getClient).toHaveBeenCalledExactlyOnceWith(43, expect.any(AbortSignal));
	expect(writeText).not.toHaveBeenCalled();
	expect(assign).not.toHaveBeenCalled();
	const choices = menuRuntime.current!;
	expect(choices.items.map((item) => item.label)).toEqual([
		'+7 900 000-00-11 · основной',
		'212131 · офис'
	]);
	await menuRuntime.select(choices, choices.items[1]!);
	if (command === 'Позвонить') expect(assign).toHaveBeenCalledExactlyOnceWith('tel:212131');
	else expect(writeText).toHaveBeenCalledExactlyOnceWith('212131');
	expect(menuRuntime.current).toBeNull();
});

it('единственный доступный номер копируется из карточки без повторного выбора', async () => {
	vi.mocked(getClient).mockResolvedValueOnce(client(43, { phones: phones.slice(1) }));
	await choose('Скопировать', 'Скопировать телефон');
	expect(writeText).toHaveBeenCalledExactlyOnceWith('212131');
	expect(menuRuntime.current).toBeNull();
});

function deferredClipboard() {
	const write = vi.fn(async (items: { data: Record<string, Promise<Blob>> }[]) => {
		const blob = await items[0]!.data['text/plain']!;
		return blob.text();
	});
	vi.stubGlobal('navigator', { clipboard: { write, writeText } });
	vi.stubGlobal(
		'ClipboardItem',
		class {
			readonly data: Record<string, Promise<Blob>>;
			constructor(data: Record<string, Promise<Blob>>) {
				this.data = data;
			}
		}
	);
	return write;
}

it('вызывает запись для WebKit до ответа с единственным номером', async () => {
	const pending = Promise.withResolvers<Client>();
	vi.mocked(getClient).mockReturnValueOnce(pending.promise);
	const write = deferredClipboard();
	const selected = choose('Скопировать', 'Скопировать телефон');
	expect(write).toHaveBeenCalledOnce();
	pending.resolve(client(43, { phones: phones.slice(1) }));
	await selected;
	await expect(write.mock.results[0]!.value).resolves.toBe('212131');
	expect(writeText).not.toHaveBeenCalled();
});

it('при нескольких номерах отменяет отложенную запись без замены буфера и сообщения об ошибке', async () => {
	const write = deferredClipboard();
	await choose('Скопировать', 'Скопировать телефон');
	await expect(write.mock.results[0]!.value).rejects.toThrow();
	expect(writeText).not.toHaveBeenCalled();
	expect(menuClipboard.preview).toBeNull();
	expect(toast.items).toHaveLength(0);
	const choices = menuRuntime.current!;
	await menuRuntime.select(choices, choices.items[0]!);
	expect(writeText).toHaveBeenCalledExactlyOnceWith('+79000000011');
});

it('при отказе запроса не подставляет устаревший основной номер из строки', async () => {
	vi.mocked(getClient).mockRejectedValueOnce(new Error('Доступ закрыт'));
	await choose('Скопировать', 'Скопировать телефон');
	expect(toast.items.at(-1)?.tone).toBe('danger');
	expect(writeText).not.toHaveBeenCalled();
	expect(menuClipboard.preview).toBeNull();
	expect(menuRuntime.current).toBeNull();
});

it('не копирует телефон для исчезнувшей строки', async () => {
	const pending = Promise.withResolvers<Client>();
	vi.mocked(getClient).mockReturnValueOnce(pending.promise);
	const selected = choose('Скопировать', 'Скопировать телефон');
	grid.remove();
	pending.resolve(client(43, { phones: phones.slice(1) }));
	await selected;
	expect(writeText).not.toHaveBeenCalled();
	expect(menuRuntime.current).toBeNull();
});

it('не копирует телефон и не открывает список по запоздалому ответу после смены сеанса', async () => {
	const pending = Promise.withResolvers<Client>();
	vi.mocked(getClient).mockReturnValueOnce(pending.promise);
	const selected = choose('Скопировать', 'Скопировать телефон');
	resetSession();
	pending.resolve(client(43, { phones }));
	await selected;
	expect(writeText).not.toHaveBeenCalled();
	expect(menuRuntime.current).toBeNull();
});

it('не раскрывает устаревшие номера поверх нового меню', async () => {
	const assign = vi.fn();
	vi.stubGlobal('window', { getSelection: () => null, location: { assign } });
	const pending = Promise.withResolvers<Client>();
	vi.mocked(getClient).mockReturnValueOnce(pending.promise);
	const selected = choose('Клиент', 'Позвонить');
	expect(getClient).toHaveBeenCalledOnce();
	grid.dispatchEvent(new MouseEvent('contextmenu', { cancelable: true }));
	const current = menuRuntime.current;
	expect(current).not.toBeNull();
	pending.resolve(client(43, { phones }));
	await selected;
	expect(menuRuntime.current).toBe(current);
	expect(assign).not.toHaveBeenCalled();
});

it.each([
	'pointerdown',
	'click',
	'focus',
	'Escape',
	'Tab',
	'ArrowDown',
	'Home',
	'scroll',
	'resize'
])('отменяет запрос телефонов при %s и не открывает меню по позднему ответу', async (event) => {
	const field = document.createElement('input');
	document.body.append(field);
	try {
		const pending = Promise.withResolvers<Client>();
		vi.mocked(getClient).mockReturnValueOnce(pending.promise);
		const selected = choose('Скопировать', 'Скопировать телефон');
		const signal = vi.mocked(getClient).mock.calls[0]![1]!;
		expect(signal.aborted).toBe(false);
		if (event === 'focus') field.focus();
		else if (event === 'scroll') grid.dispatchEvent(new Event('scroll'));
		else if (event === 'resize') window.dispatchEvent(new Event('resize'));
		else if (['Escape', 'Tab', 'ArrowDown', 'Home'].includes(event)) {
			const key = new KeyboardEvent('keydown', { key: event, bubbles: true, cancelable: true });
			grid.dispatchEvent(key);
			expect.soft(key.defaultPrevented).toBe(event === 'Escape');
		} else field.dispatchEvent(new MouseEvent(event, { bubbles: true }));
		expect.soft(signal.aborted).toBe(true);
		pending.resolve(client(43, { phones }));
		await selected;
		expect(menuRuntime.current).toBeNull();
		expect(writeText).not.toHaveBeenCalled();
		expect(toast.items).toHaveLength(0);
		if (event === 'focus') expect(field).toHaveFocus();
	} finally {
		field.remove();
	}
});
