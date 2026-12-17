import type { OrderListItem } from '$api/OrderListItem';
import type { OrderListDetails } from '$api/OrderListDetails';
import { dayNumber, isoDay, parseLocalDateTime, type LocalDateTime } from '#lib/format/date.js';

/** У вымышленных заказов витрины и тестов нет списанных деталей и ручных расходов. */
export function demoOrderDetails(
	row: Pick<OrderListItem, 'received_at' | 'issued_at' | 'service_point_id' | 'prepayment'>,
	today?: LocalDateTime
): OrderListDetails {
	const received = parseLocalDateTime(row.received_at);
	const issued = row.issued_at ? parseLocalDateTime(row.issued_at) : null;
	const paid = row.prepayment && received ? isoDay(received) : null;
	const status = issued ?? received;
	const end = issued ?? today ?? received;
	return {
		color: '',
		device_condition: '',
		completeness: '',
		work_done: '',
		internal_comment: '',
		warranty: '',
		client_address: null,
		client_source: null,
		storage: null,
		pickup_point_id: row.service_point_id,
		client_part: null,
		warranty_state: null,
		updated_at: row.issued_at ?? row.received_at,
		repair_days: received && end ? Math.max(0, dayNumber(end) - dayNumber(received)) : null,
		status_days: today && status ? Math.max(0, dayNumber(today) - dayNumber(status)) : 0,
		prepaid_on: paid,
		last_payment_on: paid,
		payment_method: null,
		extra_costs: 0,
		parts_cost: 0,
		costs: 0,
		profit: null,
		master_pay: null
	};
}
