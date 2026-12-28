// Fictional API records for unit tests of src/lib/app and src/lib/orders.
import type { Client } from '$api/Client';
import type { ClientListItem } from '$api/ClientListItem';
import type { CurrentUser } from '$api/CurrentUser';
import type { DeviceSummary } from '$api/DeviceSummary';
import type { Order } from '$api/Order';
import type { OrderListItem } from '$api/OrderListItem';
import type { ServicePoint } from '$api/ServicePoint';
import type { Status } from '$api/Status';
import { demoOrderDetails } from '#lib/demo/order-details.js';

export function item(id: number, over: Partial<OrderListItem> = {}): OrderListItem {
	const row = {
		id,
		received_at: '2026-11-15T10:24:00',
		issued_at: null,
		received_by: null,
		issued_by: null,
		client_id: id + 1000,
		partner_order_number: null,
		client_name: 'ТЕСТОВ ИВАН ПЕТРОВИЧ',
		client_phone: '+79001234567',
		client_phone_country: null,
		client_blacklisted: false,
		service_point_id: null,
		status_id: 1,
		device_type: 'Смартфон',
		brand: 'Тест',
		model: 'Модель',
		serial: '',
		serial_kind: null,
		malfunction: 'Не включается',
		master: '',
		master_user_id: null,
		estimate_from: null,
		estimate_to: null,
		prepayment: 0,
		settlement: null,
		paid: 0,
		final_price: null,
		discount: 0,
		urgency_fee: 0,
		need_call: false,
		need_parts: false,
		barcode: '',
		deleted_at: null,
		version: 1,
		...over
	};
	return { ...row, details: row.details ?? demoOrderDetails(row) };
}

export function order(id: number, over: Partial<Order> = {}): Order {
	return {
		id,
		device: null,
		client_id: id + 1000,
		partner_order_number: null,
		service_point_id: null,
		pickup_point_id: null,
		storage_cell: null,
		status_id: 1,
		status_dates: [],
		hidden_status_ids: [],
		received_at: '2026-11-15T10:24:00',
		issued_at: null,
		received_by: null,
		issued_by: null,
		device_type: 'Смартфон',
		brand: 'Тест',
		model: 'Модель',
		serial: '',
		serial_kind: null,
		color: '',
		checklist: null,
		outgoing_checklist: null,
		checklist_stamp: null,
		outgoing_checklist_stamp: null,
		device_password: '',
		device_pattern: '',
		completeness: '',
		device_condition: '',
		client_part: null,
		client_part_info: null,
		malfunction: 'Не включается',
		work_done: '',
		internal_comment: '',
		master: '',
		master_user_id: null,
		barcode: '',
		estimate_from: null,
		estimate_to: null,
		final_price: null,
		prepayment: 0,
		settlement: null,
		paid: over.prepayment ?? 0,
		extra_costs: 0,
		discount_rule: { amount: over.discount ?? 0 },
		urgency_rule: { amount: over.urgency_fee ?? 0 },
		discount: 0,
		urgency_fee: 0,
		warranty: '',
		warranty_term: null,
		need_call: false,
		need_parts: false,
		created_at: '2026-11-15T10:24:00',
		updated_at: '2026-11-15T10:24:00',
		deleted_at: null,
		version: 1,
		...over
	};
}

export function client(id: number, over: Partial<Client> = {}): Client {
	return {
		id,
		full_name: 'ТЕСТОВА АННА',
		phones: [{ phone: '+79007654321', note: '' }],
		address: '',
		note: '',
		source: '',
		blacklisted: false,
		discount_rule: { amount: 0 },
		created_at: '2026-11-15T10:24:00',
		updated_at: '2026-11-15T10:24:00',
		version: 1,
		...over
	};
}

export const STATUSES: Status[] = [
	{
		id: 1,
		name: 'Принят',
		kind: 'open',
		color: 'gray',
		warranty_intake: false,
		sort_order: 1,
		archived: false
	},
	{
		id: 2,
		name: 'Диагностика',
		kind: 'diagnostics',
		color: 'blue',
		warranty_intake: false,
		sort_order: 2,
		archived: false
	},
	{
		id: 3,
		name: 'Готов',
		kind: 'ready',
		color: 'green',
		warranty_intake: false,
		sort_order: 3,
		archived: false
	},
	{
		id: 4,
		name: 'Выдан',
		kind: 'issued',
		color: 'slate',
		warranty_intake: false,
		sort_order: 4,
		archived: false
	}
];

export const POINTS: ServicePoint[] = [
	{ id: 1, name: 'Центр', address: '', hours: '', phone: '', sort_order: 1, archived: false },
	{ id: 2, name: 'Склад', address: '', hours: '', phone: '', sort_order: 2, archived: true }
];

export function user(over: Partial<CurrentUser> = {}): CurrentUser {
	return {
		user_id: 1,
		name: 'Тестовый',
		permissions: ['orders_create', 'orders_edit'],
		open_mode: false,
		interrupted_import: null,
		...over
	};
}

export function clientListItem(id: number, over: Partial<ClientListItem> = {}): ClientListItem {
	const c = client(id);
	return {
		id: c.id,
		full_name: c.full_name,
		phones: c.phones,
		source: c.source ?? '',
		blacklisted: c.blacklisted,
		orders_count: 0,
		last_order_at: null,
		...over
	};
}

export function device(over: Partial<DeviceSummary> = {}): DeviceSummary {
	return {
		id: '0123456789abcdef0123456789abcdef',
		version: 2,
		anchor_id: 18,
		visit_count: 3,
		received_at: '2026-10-10T12:00:00',
		device_type: 'Телефон',
		brand: 'Тест',
		model: 'Модель А',
		serial: 'IMEI-00551',
		serial_kind: null,
		color: 'Синий',
		previous_serials: ['OLD-001'],
		open_order_id: null,
		active_warranties: [],
		...over
	};
}
