import type { DeviceSummary } from '$api/DeviceSummary';
import type { DeviceListQuery } from '$api/DeviceListQuery';
import type { DevicePage } from '$api/DevicePage';
import type { Client } from '$api/Client';
import type { ClientListItem } from '$api/ClientListItem';
import type { ClientListQuery } from '$api/ClientListQuery';
import type { ClientPage } from '$api/ClientPage';
import type { Order } from '$api/Order';
import type { OrderListItem } from '$api/OrderListItem';
import type { OrderListQuery } from '$api/OrderListQuery';
import type { OrderPage } from '$api/OrderPage';
import type { Status } from '$api/Status';
import type { StockItem } from '$api/StockItem';
import type { StockListQuery } from '$api/StockListQuery';
import type { StockPage } from '$api/StockPage';
import { ApiError } from '#lib/api/client.js';
import { displayName, formatPhone, shortName } from '#lib/format/index.js';
import { ru } from '#lib/i18n/ru.js';
import { matchesQuery } from '#lib/format/search.js';
import {
	deviceOf,
	orderNumberBadges,
	orderNumberQuery,
	settlementLabel
} from '#lib/orders/view.js';
import { filterCommands, type CommandGroup, type CommandItem } from '#lib/ui/commands.js';

/** Pause after the last key before the palette asks the server. */
export const PALETTE_DELAY_MS = 150;
const LIMIT = 5;

/** Недавние заказы собираются из карточки без дополнительных расчётов таблицы. */
export type PaletteOrder = Omit<OrderListItem, 'details'>;
type OrderLike = PaletteOrder | Order;

function orderCommand(
	o: OrderLike,
	statusOf?: (id: number) => Status | undefined,
	query = ''
): CommandItem {
	const status = statusOf?.(o.status_id);
	const clientName = 'client_name' in o ? o.client_name : '';
	const number = orderNumberQuery(query);
	const hint = [
		deviceOf(o),
		o.partner_order_number ? displayName(clientName) : shortName(clientName),
		number && o.serial && matchesQuery(o.serial, number) ? o.serial : '',
		settlementLabel(o)
	]
		.filter(Boolean)
		.join(' · ');
	return {
		id: `order:${o.id}`,
		label: `№ ${o.id}`,
		badges: orderNumberBadges(o, query),
		hint: hint || undefined,
		status: status ? { name: status.name, color: status.color } : undefined
	};
}

function clientCommand(c: ClientListItem): CommandItem {
	const phone = c.phones[0];
	return {
		id: `client:${c.id}`,
		label: displayName(c.full_name),
		hint: phone ? formatPhone(phone.phone, phone.country) : undefined
	};
}

export interface PaletteInput {
	devices?: DeviceSummary[];
	query: string;
	orders: PaletteOrder[];
	/** The order whose number is the query, if there is one. */
	exact: Order | null;
	clients: ClientListItem[];
	stock: StockItem[];
	recent: PaletteOrder[];
	commands: CommandItem[];
	statusOf?: (id: number) => Status | undefined;
}

/**
 * Global search groups (spec 6.10): an empty query gives «Недавние» and «Команды»; otherwise «Заказы» (the
 * order with this number first, once), «Клиенты», «Склад» and the matching «Команды».
 */
export function paletteGroups(input: PaletteInput): CommandGroup[] {
	const { statusOf } = input;
	if (input.query.trim() === '') {
		return [
			{
				id: 'recent',
				title: ru.palette.recent,
				items: input.recent.map((o) => orderCommand(o, statusOf))
			},
			{ id: 'commands', title: ru.palette.commands, items: input.commands }
		];
	}
	const exact = input.exact;
	const rest = input.orders.filter((o) => !o.deleted_at && o.id !== exact?.id);
	// The search row has the client's name; the order itself does not.
	const first: OrderLike | undefined =
		exact && !exact.deleted_at ? (input.orders.find((o) => o.id === exact.id) ?? exact) : undefined;
	const orders: OrderLike[] = first ? [first, ...rest] : rest;
	return [
		{
			id: 'orders',
			title: ru.palette.orders,
			items: orders.map((o) => orderCommand(o, statusOf, input.query))
		},
		...(input.devices?.length
			? [
					{
						id: 'devices',
						title: ru.devices.group,
						items: input.devices.map((d) => ({
							id: `device:${d.anchor_id}`,
							label: deviceOf(d) || ru.intake.device,
							hint: [d.color, d.serial, ru.devices.visits(d.visit_count)]
								.filter(Boolean)
								.join(' · ')
						}))
					}
				]
			: []),
		{ id: 'clients', title: ru.palette.clients, items: input.clients.map(clientCommand) },
		{
			id: 'stock',
			title: ru.stock.title,
			items: input.stock.map((item) => ({
				id: `stock:${item.id}`,
				label: item.display_name,
				hint: `${ru.stock.article(item.id)} · ${ru.stock.pieces(item.quantity)}`
			}))
		},
		{
			id: 'commands',
			title: ru.palette.commands,
			items: filterCommands(input.commands, input.query)
		}
	];
}

/** A query of 1 to 7 digits is an order number. */
export function exactNumber(query: string): number | null {
	const q = orderNumberQuery(query);
	return /^[1-9]\d{0,6}$/.test(q) ? Number(q) : null;
}

export interface PaletteResults {
	devices: DeviceSummary[];
	query: string;
	orders: OrderListItem[];
	exact: Order | null;
	clients: ClientListItem[];
	stock: StockItem[];
}

export interface PaletteDeps {
	listDevices(q: DeviceListQuery, signal?: AbortSignal): Promise<DevicePage>;
	listOrders(q: OrderListQuery, signal?: AbortSignal): Promise<OrderPage>;
	getOrder(id: number, signal?: AbortSignal): Promise<Order>;
	listClients(q: ClientListQuery, signal?: AbortSignal): Promise<ClientPage>;
	listStock(q: StockListQuery, signal?: AbortSignal): Promise<StockPage>;
}

interface SearchAccess {
	clients: boolean;
	stock: boolean;
}

const isAbort = (e: unknown) => e instanceof DOMException && e.name === 'AbortError';
const isNotFound = (e: unknown) => e instanceof ApiError && e.status === 404;

/**
 * Global search: PALETTE_DELAY_MS after the last key, each one aborting the one before.
 * An empty query answers `null` at once (the palette shows «Недавние»).
 */
export function createPaletteSearch(
	deps: PaletteDeps,
	on: { result(r: PaletteResults | null): void; error(e: unknown, query: string): void }
) {
	let timer: ReturnType<typeof setTimeout> | undefined;
	let controller: AbortController | null = null;

	function cancel() {
		clearTimeout(timer);
		timer = undefined;
		controller?.abort();
		controller = null;
	}

	async function run(query: string, c: AbortController, access: SearchAccess) {
		const n = exactNumber(query);
		const page = { query, limit: LIMIT };
		const [orders, exact, clients, stock, devices] = await Promise.allSettled([
			deps.listOrders(page, c.signal).then((p) => p.items),
			n === null
				? null
				: deps.getOrder(n, c.signal).catch((e: unknown) => {
						if (isNotFound(e)) return null;
						throw e;
					}),
			access.clients ? deps.listClients(page, c.signal).then((p) => p.items) : [],
			access.stock ? deps.listStock(page, c.signal).then((p) => p.items) : [],
			deps.listDevices({ q: query, limit: LIMIT }, c.signal).then((p) => p.items)
		]);
		if (c.signal.aborted) return;
		controller = null;
		on.result({
			query,
			orders: orders.status === 'fulfilled' ? orders.value : [],
			exact: exact.status === 'fulfilled' ? exact.value : null,
			clients: clients.status === 'fulfilled' ? clients.value : [],
			devices: devices.status === 'fulfilled' ? devices.value : [],
			stock: stock.status === 'fulfilled' ? stock.value : []
		});
		const failure = [orders, exact, clients, stock, devices].find((r) => r.status === 'rejected');
		if (failure && !isAbort(failure.reason)) on.error(failure.reason, query);
	}

	return {
		search(raw: string, access: SearchAccess): void {
			cancel();
			const query = raw.trim();
			if (query === '') {
				on.result(null);
				return;
			}
			timer = setTimeout(() => {
				timer = undefined;
				const c = new AbortController();
				controller = c;
				void run(query, c, access);
			}, PALETTE_DELAY_MS);
		},
		cancel
	};
}

/** A list row made of an order and its client (the API has no list of orders by numbers). */
export function listItemOf(o: Order, c: Client | null): PaletteOrder {
	return {
		id: o.id,
		received_at: o.received_at,
		issued_at: o.issued_at,
		received_by: o.received_by,
		issued_by: o.issued_by,
		client_id: o.client_id,
		partner_order_number: o.partner_order_number,
		client_name: c?.full_name ?? '',
		client_phone: c?.phones[0]?.phone ?? '',
		client_phone_country: c?.phones[0]?.country ?? null,
		client_blacklisted: c?.blacklisted ?? false,
		service_point_id: o.service_point_id,
		status_id: o.status_id,
		device_type: o.device_type,
		brand: o.brand,
		model: o.model,
		serial: o.serial,
		serial_kind: o.serial_kind ?? null,
		malfunction: o.malfunction,
		master: o.master,
		master_user_id: o.master_user_id,
		estimate_from: o.estimate_from,
		estimate_to: o.estimate_to,
		prepayment: o.prepayment,
		paid: o.paid ?? o.prepayment,
		settlement: o.settlement,
		final_price: o.final_price,
		discount: o.discount,
		urgency_fee: o.urgency_fee,
		need_call: o.need_call,
		need_parts: o.need_parts,
		barcode: o.barcode,
		deleted_at: o.deleted_at,
		version: o.version
	};
}

/** «Недавние»: the orders of these numbers in the same order; an order that is gone is skipped. */
export async function loadRecent(
	ids: number[],
	deps: { getOrder(id: number): Promise<Order>; getClient(id: number): Promise<Client> }
): Promise<PaletteOrder[]> {
	const orders = await Promise.all(ids.map((id) => deps.getOrder(id).catch(() => null)));
	const found = orders.filter((o): o is Order => o !== null && o.deleted_at === null);
	const clientIds = [...new Set(found.map((o) => o.client_id))];
	const clients = await Promise.all(clientIds.map((id) => deps.getClient(id).catch(() => null)));
	const byId = new Map(clients.flatMap((c) => (c ? [[c.id, c] as const] : [])));
	return found.map((o) => listItemOf(o, byId.get(o.client_id) ?? null));
}
