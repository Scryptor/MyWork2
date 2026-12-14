import type { OrderPayments } from '$api/OrderPayments';
import type { Order } from '$api/Order';

/** При удалении сервер отвечает без тела. Передаём заказ до удаления, чтобы списки перечитали состав. */
export type OrderChange = 'created' | 'updated' | 'deleted';

type Listener = (o: Order, change: OrderChange) => void;

let listeners: Listener[] = [];

/** An order was changed here (panel, bulk action, intake): lists and the summary catch up. */
export function emitOrderChanged(o: Order, change: OrderChange = 'updated'): void {
	for (const fn of listeners) fn(o, change);
}

/** Listens to changed orders; returns the unsubscribe. */
export function onOrderChanged(fn: Listener): () => void {
	const own: Listener = (o, change) => fn(o, change);
	listeners = [...listeners, own];
	return () => {
		listeners = listeners.filter((l) => l !== own);
	};
}

export type PaymentSums = Pick<OrderPayments, 'prepayment' | 'paid'> &
	Partial<Pick<OrderPayments, 'settlement' | 'order_version'>>;
type PaidListener = (orderId: number, sums: PaymentSums) => void;

let paidListeners: PaidListener[] = [];

export function emitOrderPaid(orderId: number, sums: PaymentSums): void {
	for (const fn of paidListeners) fn(orderId, sums);
}

export function onOrderPaid(fn: PaidListener): () => void {
	const own: PaidListener = (id, sums) => fn(id, sums);
	paidListeners = [...paidListeners, own];
	return () => {
		paidListeners = paidListeners.filter((listener) => listener !== own);
	};
}
