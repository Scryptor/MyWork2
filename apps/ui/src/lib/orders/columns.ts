import type { OrderListItem } from '$api/OrderListItem';
import type { OrderSortField } from '$api/OrderSortField';
import type { Permission } from '$api/Permission';
import type { Snippet } from 'svelte';
import { ru } from '#lib/i18n/ru.js';
import type { Column } from '#lib/ui/table/types.js';

type Spec = Omit<Column<OrderListItem>, 'id' | 'cell' | 'sortable'>;

const BASE_COLUMNS = {
	// При 1280×720 девять начальных колонок помещаются без горизонтальной прокрутки.
	id: { header: '№', width: 64 },
	received: { header: 'Принят', width: 120 },
	client: { header: 'Клиент', width: 200, minWidth: 104, flex: true },
	device: { header: 'Устройство', width: 180, minWidth: 92, flex: true },
	malfunction: { header: 'Неисправность', width: 220, minWidth: 90, flex: true },
	status: { header: 'Статус', width: 150 },
	receiver: {
		header: ru.orders.receiver,
		width: 150,
		minWidth: 104,
		flex: true,
		hiddenByDefault: true,
		initialPosition: { before: 'master' }
	},
	master: { header: 'Мастер', width: 96 },
	issuer: {
		header: ru.orders.issuer,
		width: 150,
		minWidth: 104,
		flex: true,
		hiddenByDefault: true,
		initialPosition: { after: 'master' }
	},
	amount: { header: 'Сумма', width: 132, align: 'end' },
	flags: { header: 'Отметки', width: 100 },
	phone: { header: 'Телефон', width: 150, hiddenByDefault: true },
	type: { header: 'Тип', width: 120, hiddenByDefault: true },
	serial: { header: 'Серийный/IMEI', width: 170, hiddenByDefault: true },
	point: { header: 'Точка', width: 110, hiddenByDefault: true },
	issued: { header: 'Выдан', width: 132, hiddenByDefault: true },
	prepayment: { header: 'Предоплата', width: 120, align: 'end', hiddenByDefault: true },
	paid: { header: ru.order.payments.paid, width: 120, align: 'end', hiddenByDefault: true },
	remaining: {
		header: ru.order.payments.remaining,
		width: 192,
		align: 'end',
		hiddenByDefault: true
	},
	barcode: { header: 'Штрихкод', width: 140, hiddenByDefault: true }
} satisfies Record<string, Spec>;

function extra(header: string, width: number, align?: Spec['align']): Spec {
	return { header, width, align, hiddenByDefault: true };
}

const DETAIL_COLUMNS = {
	brand: extra(ru.order.brand, 130),
	model: extra(ru.order.model, 160),
	color: extra(ru.order.color, 112),
	device_condition: extra(ru.order.condition, 210),
	completeness: extra(ru.order.completeness, 200),
	client_address: extra('Адрес клиента', 240),
	client_source: extra('Источник клиента', 190),
	work_done: extra(ru.order.workDone, 280),
	internal_comment: extra('Внутренний комментарий', 280),
	warranty: extra(ru.order.warranty, 144),
	estimate: extra('Предварительная оценка', 212, 'end'),
	final_price: extra(ru.order.finalPrice, 148, 'end'),
	discount: extra(ru.order.discount, 120, 'end'),
	urgency_fee: extra('Наценка за срочность', 190, 'end'),
	need_parts: extra(ru.flags.needParts, 168),
	extra_costs: extra(ru.order.extraCosts, 168, 'end'),
	parts_cost: extra(ru.orderParts.title, 132, 'end'),
	costs: extra('Себестоимость', 152, 'end'),
	profit: extra(ru.reports.profit, 132, 'end'),
	master_pay: extra('Начислено мастеру', 176, 'end'),
	prepaid_on: extra('Дата последней предоплаты', 238),
	last_payment_on: extra('Дата последнего платежа', 220),
	payment_method: extra('Способ последнего платежа', 238),
	storage: extra(ru.order.storage, 200),
	pickup_point: extra(ru.order.pickup, 164),
	repair_days: extra('Дней в ремонте', 148, 'end'),
	status_days: extra('Дней в статусе', 144, 'end'),
	partner_order_number: extra(ru.order.partnerNumber, 210),
	client_part: extra(ru.order.clientPart, 256),
	warranty_state: extra('Решение по гарантии', 248),
	updated_at: extra('Изменён', 218)
};

const SPECS = { ...BASE_COLUMNS, ...DETAIL_COLUMNS };
export type OrderColumnId = keyof typeof SPECS;
export type DetailColumnId = keyof typeof DETAIL_COLUMNS;
export const ORDER_COLUMN_IDS = Object.keys(SPECS) as OrderColumnId[];

export function isDetailColumn(id: string): id is DetailColumnId {
	return Object.hasOwn(DETAIL_COLUMNS, id);
}

/** Ограничения одинаковы для меню, видимых колонок и сортировки из ссылки или «Моих видов». */
export function canShowOrderColumn(id: string, permissions: readonly Permission[]): boolean {
	switch (id) {
		case 'client_address':
		case 'client_source':
			return permissions.includes('clients_view') || permissions.includes('orders_create');
		case 'profit':
		case 'master_pay':
			return permissions.includes('reports_view');
		case 'storage':
			return permissions.includes('stock_view');
		default:
			return true;
	}
}

/** У четырёх старых колонок ключи в адресе и в API различаются. */
function sortField(id: OrderColumnId): OrderSortField {
	switch (id) {
		case 'received':
			return 'received_at';
		case 'issued':
			return 'issued_at';
		case 'client':
			return 'client_name';
		case 'type':
			return 'device_type';
		default:
			return id;
	}
}

export const SORT_FIELD: Record<string, OrderSortField> = Object.fromEntries(
	ORDER_COLUMN_IDS.map((id) => [id, sortField(id)])
);

// При поиске пометка помещается рядом с номером. Остальные колонки делятся
// шириной до своих минимумов. Сохранённые размеры учитывает сама таблица.
const PARTNER_COLUMNS: Partial<Record<OrderColumnId, Partial<Spec>>> = {
	id: { width: 224, minWidth: 188, flex: true },
	received: { minWidth: 108, flex: true },
	client: { minWidth: 112 },
	status: { minWidth: 126, flex: true },
	master: { minWidth: 76, flex: true },
	amount: { minWidth: 80, flex: true },
	flags: { minWidth: 76, flex: true }
};

export interface OrderColumnsContext {
	cells: Record<keyof typeof BASE_COLUMNS, Snippet<[OrderListItem]>>;
	detailCell: Snippet<[OrderListItem, string]>;
	permissions: readonly Permission[];
	showPartnerNumbers?: boolean;
}

/** Порядок при первом открытии. Таблица восстанавливает сохранённый порядок, ширину и видимость. */
export function orderColumns(ctx: OrderColumnsContext): Column<OrderListItem>[] {
	return ORDER_COLUMN_IDS.filter((id) => canShowOrderColumn(id, ctx.permissions)).map((id) => ({
		id,
		...SPECS[id],
		...(ctx.showPartnerNumbers && PARTNER_COLUMNS[id]),
		sortable: true,
		cell: isDetailColumn(id) ? ctx.detailCell : ctx.cells[id]
	}));
}
