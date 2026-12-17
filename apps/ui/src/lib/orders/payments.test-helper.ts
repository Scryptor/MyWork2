import type { OrderSettlement } from '$api/OrderSettlement';
import type { OrderPayment } from '$api/OrderPayment';
import type { OrderPayments } from '$api/OrderPayments';

export const payment: OrderPayment = {
	reversal_of: null,
	id: 8,
	day: '2026-11-18',
	payment_method: null,
	payment_time: null,
	amount: 150_000,
	received_by: 'Иванов',
	stage: 'before_issue',
	added_by_name: 'Тестовый',
	added_at: '2026-11-18T10:00:00',
	legacy: false
};

export function sums(...payments: OrderPayment[]): OrderPayments {
	return {
		settlement: null,
		order_version: 1,
		payments,
		paid: payments.reduce((sum, p) => sum + p.amount, 0),
		prepayment: payments.reduce((sum, p) => sum + (p.stage === 'before_issue' ? p.amount : 0), 0)
	};
}

export function settlement(
	kind: OrderSettlement['kind'],
	values: Partial<OrderSettlement> = {}
): OrderSettlement {
	return {
		kind,
		waiver: 0,
		buyout: 0,
		verified_debt: 0,
		verified_paid: 0,
		reason: '',
		decision_id: null,
		can_verify: kind === 'historical' || kind === 'verified_history',
		...values
	};
}
