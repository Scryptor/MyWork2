// @vitest-environment node
import { settlement } from '#lib/orders/payments.test-helper.js';
import type { ClientListQuery } from '$api/ClientListQuery';
import type { ClientPage } from '$api/ClientPage';
import type { Order } from '$api/Order';
import type { StockListQuery } from '$api/StockListQuery';
import type { StockPage } from '$api/StockPage';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { stockItem } from '#lib/stock/places.test-helper.js';
import { ApiError } from '#lib/api/client.js';
import type { CommandItem } from '#lib/ui/commands.js';
import { STATUSES, device, client, clientListItem, item, order } from './fixtures.test-helper.js';
import {
	PALETTE_DELAY_MS,
	createPaletteSearch,
	exactNumber,
	listItemOf,
	loadRecent,
	paletteGroups,
	type PaletteResults
} from './palette.js';

const allSources = { clients: true, stock: true };

const COMMANDS: CommandItem[] = [
	{ id: 'cmd:intake', label: 'Принять устройство' },
	{ id: 'cmd:theme:dark', label: 'Тема: тёмная' }
];
const statusOf = (id: number) => STATUSES.find((s) => s.id === id);

describe('paletteGroups', () => {
	it('пометка нашего номера сохраняется при уточнении запроса по названию сервиса', () => {
		const rows = paletteGroups({
			query: 'Орбита № 1220',
			orders: [item(1220), item(1842, { partner_order_number: '1220' })],
			exact: null,
			recent: [],
			stock: [],
			clients: [],
			commands: []
		})[0]!.items;
		expect(rows[0]?.badges).toEqual([{ text: 'Наш номер', tone: 'accent' }]);
	});
	it('удалённый наш заказ не подменяет действующий заказ партнёра', () => {
		const rows = paletteGroups({
			query: '1220',
			orders: [item(1842, { partner_order_number: '1220' })],
			exact: order(1220, { deleted_at: '2026-12-16T10:00:00' }),
			recent: [],
			stock: [],
			clients: [],
			commands: []
		})[0]!.items;
		expect(rows.map((r) => r.id)).toEqual(['order:1842']);
		expect(rows[0]?.badges).toEqual([{ text: 'У партнёра № 1220', tone: 'info' }]);
	});

	it('при совпадении номеров первый заказ наш, два сервиса идут с разными подписями', () => {
		const orbit = item(1842, {
			client_name: 'Мастерская Орбита',
			partner_order_number: '1220',
			brand: 'Samsung',
			model: 'A52',
			status_id: 3
		});
		const rows = paletteGroups({
			query: '№ 1220',
			orders: [
				item(1220),
				orbit,
				item(1731, { client_name: 'СЦ Маяк', partner_order_number: '1220' }),
				item(1930, { serial: 'IMEI-1220' })
			],
			exact: order(1220),
			clients: [],
			stock: [],
			recent: [],
			commands: [],
			statusOf
		})[0]!.items;
		expect(rows.map((i) => i.id)).toEqual(['order:1220', 'order:1842', 'order:1731', 'order:1930']);
		expect(rows[0]?.badges).toEqual([{ text: 'Наш номер', tone: 'accent' }]);
		expect(rows[1]).toMatchObject({
			label: '№ 1842',
			badges: [{ text: 'У партнёра № 1220', tone: 'info' }],
			hint: 'Samsung A52 · Мастерская Орбита',
			status: { name: 'Готов' }
		});
		expect(rows[2]?.hint).toContain('СЦ Маяк');
		expect(rows[3]?.badges).toHaveLength(0);
	});

	it('у одного заказа с совпавшими номерами есть обе пометки, недавние сохраняют номер партнёра', () => {
		const o = order(1220, { partner_order_number: '1220' });
		const row = listItemOf(o, client(o.client_id));
		const entries = {
			orders: [row],
			exact: o,
			recent: [row],
			clients: [],
			stock: [],
			commands: []
		};
		const result = paletteGroups({ ...entries, query: '1220' })[0]!.items;
		expect(result).toHaveLength(1);
		expect(result[0]?.badges?.map((b) => b.text)).toEqual(['Наш номер', 'У партнёра № 1220']);
		const recent = paletteGroups({ ...entries, query: '' })[0]!.items;
		expect(recent[0]?.badges?.map((b) => b.text)).toEqual(['У партнёра № 1220']);
	});

	it('puts the exact order number first without a duplicate', () => {
		const g = paletteGroups({
			query: '104',
			orders: [item(10481), item(104)],
			exact: order(104),
			clients: [],
			stock: [],
			recent: [],
			commands: []
		});
		expect(g[0]!.items.map((i) => i.id)).toEqual(['order:104', 'order:10481']);
	});

	it('empty query shows recent and commands', () => {
		const g = paletteGroups({
			query: '  ',
			orders: [item(5)],
			exact: null,
			clients: [clientListItem(7)],
			stock: [],
			recent: [item(3), item(1)],
			commands: COMMANDS
		});
		expect(g.map((x) => x.title)).toEqual(['Недавние', 'Команды']);
		expect(g[0]!.items.map((i) => i.id)).toEqual(['order:3', 'order:1']);
		expect(g[1]!.items).toEqual(COMMANDS);
	});

	it('an order shows its device, client and status; an exact order outside the search comes first', () => {
		const g = paletteGroups({
			query: '42',
			orders: [item(4200, { brand: 'Samsung', model: 'A52', client_name: 'ПЕТРОВ ВИКТОР' })],
			exact: order(42, { brand: '', model: '', device_type: 'Ноутбук', status_id: 3 }),
			clients: [],
			stock: [],
			recent: [],
			commands: [],
			statusOf
		});
		const [exact, other] = g[0]!.items;
		expect(exact).toMatchObject({
			id: 'order:42',
			label: '№ 42',
			hint: 'Ноутбук',
			status: { name: 'Готов', color: 'green' }
		});
		expect(other).toMatchObject({ label: '№ 4200', hint: 'Samsung A52 · Петров В.' });
	});

	it('shows matching orders, clients, stock and commands', () => {
		const g = paletteGroups({
			query: 'тём',
			orders: [],
			exact: null,
			clients: [
				clientListItem(7, {
					full_name: 'ТЁМКИН ОЛЕГ',
					phones: [{ phone: '89211234567', note: '' }]
				})
			],
			stock: [stockItem()],
			recent: [item(1)],
			commands: COMMANDS
		});
		expect(g.map((x) => x.title)).toEqual(['Заказы', 'Клиенты', 'Склад', 'Команды']);
		expect(g[1]!.items).toEqual([
			{ id: 'client:7', label: 'Тёмкин Олег', hint: '+7 921 123-45-67' }
		]);
		expect(g[2]!.items).toEqual([
			{ id: 'stock:7', label: 'Дисплей iPhone', hint: 'Арт. 7 · 5 шт.' }
		]);
		expect(g[3]!.items.map((i) => i.id)).toEqual(['cmd:theme:dark']);
	});
});

describe('exactNumber', () => {
	it('is a number of 1 to 7 digits', () => {
		expect(exactNumber('104')).toBe(104);
		expect(exactNumber(' № 1220 ')).toBe(1220);
		expect(exactNumber('001220')).toBeNull();
		expect(exactNumber(' 1234567 ')).toBe(1234567);
		expect(exactNumber('12345678')).toBeNull();
		expect(exactNumber('0')).toBeNull();
		expect(exactNumber('10a')).toBeNull();
		expect(exactNumber('')).toBeNull();
	});
});

describe('createPaletteSearch', () => {
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => vi.useRealTimers());

	function setup() {
		const signals: AbortSignal[] = [];
		const deps = {
			listDevices: vi.fn(async () => ({ items: [device()], total: 1 })),
			listOrders: vi.fn(async (_q: unknown, signal?: AbortSignal) => {
				if (signal) signals.push(signal);
				return { items: [item(104)], total: 1 };
			}),
			getOrder: vi.fn<(id: number, signal?: AbortSignal) => Promise<Order>>(async (id) =>
				order(id)
			),
			listClients: vi.fn<(q: ClientListQuery, signal?: AbortSignal) => Promise<ClientPage>>(
				async () => ({ items: [clientListItem(7)], total: 1 })
			),
			listStock: vi.fn<(q: StockListQuery, signal?: AbortSignal) => Promise<StockPage>>(
				async () => ({ items: [stockItem()], total: 1, place: null })
			)
		};
		const results: (PaletteResults | null)[] = [];
		const errors: [unknown, string][] = [];
		const search = createPaletteSearch(deps, {
			result: (r) => results.push(r),
			error: (e, query) => errors.push([e, query])
		});
		return { deps, signals, results, errors, search };
	}

	it('waits 150 ms after the last key and asks orders, the exact number and clients', async () => {
		const { deps, results, search } = setup();
		search.search('1', allSources);
		search.search('10', allSources);
		search.search('104', allSources);
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS - 1);
		expect(deps.listOrders).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1);
		expect(deps.listOrders).toHaveBeenCalledTimes(1);
		expect(deps.listOrders.mock.calls[0]![0]).toEqual({ query: '104', limit: 5 });
		expect(deps.getOrder.mock.calls[0]![0]).toBe(104);
		expect(deps.listClients.mock.calls[0]![0]).toEqual({ query: '104', limit: 5 });
		expect(deps.listStock).toHaveBeenCalledWith(
			{ query: '104', limit: 5 },
			expect.any(AbortSignal)
		);
		expect(results).toEqual([
			{
				query: '104',
				orders: [item(104)],
				exact: order(104),
				clients: [clientListItem(7)],
				stock: [stockItem()],
				devices: [device()]
			}
		]);
	});

	it('аппараты находятся отдельно по полному серийному номеру', async () => {
		const { deps, results, search } = setup();
		search.search('IMEI-00551', allSources);
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		expect(deps.listDevices).toHaveBeenCalledWith(
			{ q: 'IMEI-00551', limit: 5 },
			expect.any(AbortSignal)
		);
		const groups = paletteGroups({ ...results[0]!, commands: [], recent: [] });
		expect(groups.find((g) => g.id === 'devices')?.items[0]).toMatchObject({
			id: 'device:18',
			label: 'Тест Модель А'
		});
	});

	it('only searches the sources available to this employee', async () => {
		const { deps, results, search } = setup();
		search.search('деталь', { clients: false, stock: true });
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		expect(deps.listClients).not.toHaveBeenCalled();
		expect(results[0]).toMatchObject({ stock: [stockItem()], clients: [] });

		search.search('Петров', { clients: true, stock: false });
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		expect(deps.listStock).toHaveBeenCalledTimes(1);
		expect(results[1]).toMatchObject({ stock: [], clients: [clientListItem(7)] });
	});

	it('a stock failure keeps the orders and clients that were found', async () => {
		const { deps, results, errors, search } = setup();
		deps.listStock.mockRejectedValueOnce(new Error('Нет связи'));
		search.search('Петров', allSources);
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		expect(results[0]).toMatchObject({
			orders: [item(104)],
			clients: [clientListItem(7)],
			stock: []
		});
		expect(errors).toHaveLength(1);
	});

	it('a new query aborts the request in flight; its late answer is dropped', async () => {
		const { deps, signals, results, search } = setup();
		let release: () => void = () => {};
		deps.listOrders.mockImplementationOnce(async (_q: unknown, signal?: AbortSignal) => {
			if (signal) signals.push(signal);
			await new Promise<void>((done) => (release = done));
			return { items: [item(1)], total: 1 };
		});
		search.search('старый', allSources);
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		search.search('новый', allSources);
		expect(signals[0]!.aborted).toBe(true);
		release();
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		expect(results.map((r) => r?.query)).toEqual(['новый']);
	});

	it('a missing exact number is silent, a text query does not ask for it', async () => {
		const { deps, results, errors, search } = setup();
		deps.getOrder.mockRejectedValueOnce(new ApiError(404, 'not_found', 'Нет', null));
		search.search('999', allSources);
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		expect(results[0]).toMatchObject({ exact: null });
		search.search('Петров', allSources);
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		expect(deps.getOrder).toHaveBeenCalledTimes(1);
		expect(errors).toEqual([]);
	});

	it('an empty query answers null at once; other failures go to error', async () => {
		const { deps, results, errors, search } = setup();
		search.search('   ', allSources);
		expect(results).toEqual([null]);
		deps.listClients.mockRejectedValueOnce(
			new ApiError(0, 'network', 'Нет связи с сервером', null)
		);
		search.search('Петров', allSources);
		await vi.advanceTimersByTimeAsync(PALETTE_DELAY_MS);
		expect(errors).toHaveLength(1);
		expect(errors[0]![1]).toBe('Петров');
		expect(results[1]).toMatchObject({ orders: [item(104)], stock: [stockItem()], clients: [] });
	});
});

describe('loadRecent', () => {
	it('сохраняет тип цифрового серийного номера в недавних заказах', async () => {
		const serial = '001234567890123';
		const rows = await loadRecent([5], {
			getOrder: async (id) => order(id, { serial, serial_kind: 'sn' }),
			getClient: async (id) => client(id)
		});
		expect(rows[0]).toMatchObject({ serial, serial_kind: 'sn' });
	});

	it('оставляет тип пустым в недавнем заказе со старого сервера', () => {
		const old = order(5);
		Reflect.deleteProperty(old, 'serial_kind');
		expect(listItemOf(old, null).serial_kind).toBeNull();
	});

	it('сохраняет приёмщика и выдающего при загрузке недавнего заказа', async () => {
		const received_by = { user_id: 3, name: 'Ирина', at: '2026-12-01T10:00:00' };
		const issued_by = { user_id: 7, name: 'Олег', at: '2026-12-01T13:00:00' };
		const rows = await loadRecent([5], {
			getOrder: async (id) => order(id, { received_by, issued_by }),
			getClient: async (id) => client(id)
		});
		expect(rows[0]).toMatchObject({ received_by, issued_by });
	});

	it('keeps the order of the numbers, adds the client and skips orders that are gone', async () => {
		const getOrder = vi.fn(async (id: number) => {
			if (id === 2) throw new ApiError(404, 'not_found', 'Нет', null);
			return order(id, { client_id: 70 });
		});
		const getClient = vi.fn(async (id: number) => client(id, { full_name: 'ПЕТРОВ ВИКТОР' }));
		const items = await loadRecent([3, 2, 1], { getOrder, getClient });
		expect(items.map((i) => i.id)).toEqual([3, 1]);
		expect(items[0]).toMatchObject({ client_id: 70, client_name: 'ПЕТРОВ ВИКТОР' });
		expect(getClient).toHaveBeenCalledTimes(1);
	});
});

it('быстрый поиск по номеру показывает фактический долг, остальные результаты различают переплату и неизвестный расчёт', () => {
	const groups = paletteGroups({
		query: '7',
		exact: order(7, {
			final_price: 500_000,
			paid: 30_000,
			settlement: settlement('verified_history', { verified_debt: 80_000 })
		}),
		orders: [
			item(71, { final_price: 200_000, paid: 210_000, settlement: settlement('settled') }),
			item(72, { final_price: 500_000, settlement: settlement('historical') })
		],
		clients: [],
		stock: [],
		commands: [],
		recent: []
	});
	const hints = groups[0]!.items.map((i) => i.hint);
	expect(hints[0]).toMatch(/Долг 500\s₽/);
	expect(hints[1]).toMatch(/Переплата 100\s₽/);
	expect(hints[2]).toContain('Расчёт неизвестен');
});
