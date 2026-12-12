import type { OrderPayment } from '$api/OrderPayment';
import type { OrderPayments } from '$api/OrderPayments';

export const payment: OrderPayment = {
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
		payments,
		paid: payments.reduce((sum, p) => sum + p.amount, 0),
		prepayment: payments.reduce((sum, p) => sum + (p.stage === 'before_issue' ? p.amount : 0), 0)
	};
}
