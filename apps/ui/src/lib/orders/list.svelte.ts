import type { Order } from '$api/Order';
import type { OrderListItem } from '$api/OrderListItem';
import type { OrderListQuery } from '$api/OrderListQuery';
import type { StatusKind } from '$api/StatusKind';
import type { OrderPage } from '$api/OrderPage';
import { listOrders } from '#lib/api/orders.js';
import { createPagedList } from '#lib/app/paged-list.svelte.js';

import type { PaymentSums } from './events.js';

export { PAGE_SIZE } from '#lib/app/paged-list.svelte.js';

/**
 * The fields of a row that come from the order itself; the client's stay as the list has them. The list
 * of orders and the client's card take a changed order into its row with it.
 */
export function withOrder(row: OrderListItem, o: Order, kind?: StatusKind): OrderListItem {
	return {
		...row,
		partner_order_number: o.partner_order_number,
		received_at: o.received_at,
		issued_at: o.issued_at,
		received_by: o.received_by,
		issued_by: o.issued_by,
		service_point_id: o.service_point_id,
		status_id: o.status_id,
		device_type: o.device_type,
		brand: o.brand,
		model: o.model,
		serial: o.serial,
		malfunction: o.malfunction,
		master: o.master,
		estimate_from: o.estimate_from,
		estimate_to: o.estimate_to,
		// Платежи не меняют версию заказа. После возврата в работу все они снова до выдачи.
		prepayment:
			row.status_id !== o.status_id && kind && kind !== 'issued' ? row.paid : row.prepayment,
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

export function withPaid(row: OrderListItem, sums: PaymentSums): OrderListItem {
	if (sums.order_version !== undefined && sums.order_version < row.version) return row;
	return {
		...row,
		prepayment: sums.prepayment,
		paid: sums.paid,
		settlement: sums.settlement === undefined ? row.settlement : sums.settlement
	};
}

/**
 * The orders of the list, page by page (see `createPagedList`). An order changed here updates the order
 * fields of its row; an older answer changes nothing.
 */
export function createOrderList(
	fetchPage: (q: OrderListQuery, signal?: AbortSignal) => Promise<OrderPage> = listOrders
) {
	const list = createPagedList<OrderListItem, OrderListQuery>(fetchPage);
	return Object.assign(list, {
		replace(o: Order, kind?: StatusKind): void {
			list.update(o.id, (row) => (o.version < row.version ? undefined : withOrder(row, o, kind)));
		}
	});
}

export type OrderList = ReturnType<typeof createOrderList>;
