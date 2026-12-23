import type { OrderWarrantyCase } from '$api/OrderWarrantyCase';
import type { PaymentStatus } from '$api/PaymentStatus';
import type { PaymentStatusRequest } from '$api/PaymentStatusRequest';
import type { OrderPayments } from '$api/OrderPayments';
import type { NewOrderPayment } from '$api/NewOrderPayment';
import type { AuditPage } from '$api/AuditPage';
import type { FrequentWorksQuery } from '$api/FrequentWorksQuery';
import type { HandoffPerson } from '$api/HandoffPerson';
import type { IssueRequest } from '$api/IssueRequest';
import type { NewOrderComment } from '$api/NewOrderComment';
import type { OrderComment } from '$api/OrderComment';
import type { OrderCommentPage } from '$api/OrderCommentPage';
import type { NewOrder } from '$api/NewOrder';
import type { NewWarrantyCase } from '$api/NewWarrantyCase';
import type { Order } from '$api/Order';
import type { OrderDeleteQuery } from '$api/OrderDeleteQuery';
import type { OrderListItem } from '$api/OrderListItem';
import type { OrderListQuery } from '$api/OrderListQuery';
import type { OrderPage } from '$api/OrderPage';
import type { OrderPatch } from '$api/OrderPatch';
import type { OrderSummary } from '$api/OrderSummary';
import type { OrderValueField } from '$api/OrderValueField';
import type { HistoryQuery } from '$api/HistoryQuery';
import type { SettlementRequest } from '$api/SettlementRequest';
import type { StatusChange } from '$api/StatusChange';
import { request, requestWithHeaders } from './client.js';
import { requestOrderView } from './order-query.js';

export const listOrders = (q: OrderListQuery, signal?: AbortSignal) =>
	requestOrderView(q, (query) => request<OrderPage>('GET', '/orders', { query, signal }), signal);

export const handoffPeople = (signal?: AbortSignal) =>
	request<HandoffPerson[]>('GET', '/orders/handoff-people', { signal });

export const frequentWorks = (deviceType: string, signal?: AbortSignal) =>
	request<string[]>('GET', '/orders/frequent-works', {
		query: { device_type: deviceType } satisfies FrequentWorksQuery,
		signal
	});

export const getOrder = (id: number, signal?: AbortSignal) =>
	request<Order>('GET', `/orders/${id}`, { signal });

export const updateOrder = (id: number, version: number, patch: OrderPatch) =>
	request<Order>('PATCH', `/orders/${id}`, { query: { version }, body: patch });

export const deleteOrder = (id: number, query: Required<OrderDeleteQuery>) =>
	request<void>('DELETE', `/orders/${id}`, { query });

export const changeStatus = (id: number, version: number, change: StatusChange) =>
	request<Order>('POST', `/orders/${id}/status`, { query: { version }, body: change });

function orderResult({ data, headers }: { data: Order; headers: Headers }) {
	return { order: data, replayed: headers.get('X-MW-Replayed') === '1' };
}

/** При `replayed` заказ уже был выдан, повторный запрос не добавил платёж. */
export async function issueOrder(id: number, version: number, req: IssueRequest = {}) {
	const result = await requestWithHeaders<Order>('POST', `/orders/${id}/issue`, {
		query: { version },
		body: req
	});
	return orderResult(result);
}

/** `replayed`: the server answered an attempt that had already made this order (`X-MW-Replayed: 1`). */
export async function createOrder(
	n: NewOrder,
	signal?: AbortSignal
): Promise<{ order: Order; replayed: boolean }> {
	return orderResult(await requestWithHeaders<Order>('POST', '/orders', { body: n, signal }));
}

export const ordersByBarcode = (code: string) =>
	request<OrderListItem[]>('GET', '/orders/by-barcode', { query: { code } });

export const orderSummary = (pointId: number | null) =>
	request<OrderSummary>('GET', '/orders/summary', { query: { service_point_id: pointId } });

export const orderValues = (
	field: OrderValueField,
	query: string,
	brand?: string,
	signal?: AbortSignal
) => request<string[]>('GET', '/orders/values', { query: { field, query, brand }, signal });

export const orderHistory = (id: number, page?: HistoryQuery) =>
	request<AuditPage>('GET', `/orders/${id}/history`, { query: { ...page } });

export const listOrderWarrantyCases = (id: number, signal?: AbortSignal) =>
	request<OrderWarrantyCase[]>('GET', `/orders/${id}/warranty-cases`, { signal });

export const acceptWarrantyCase = (id: number, version: number, c: NewWarrantyCase) =>
	request<Order>('POST', `/orders/${id}/warranty-case`, { query: { version }, body: c });

export const orderComments = (id: number, limit: number, beforeId?: number, signal?: AbortSignal) =>
	request<OrderCommentPage>('GET', `/orders/${id}/comments`, {
		query: { limit, before_id: beforeId },
		signal
	});

export const addOrderComment = (id: number, body: NewOrderComment) =>
	request<OrderComment>('POST', `/orders/${id}/comments`, { body });

export const resolveSettlement = (id: number, version: number, body: SettlementRequest) =>
	request<Order>('POST', `/orders/${id}/settlement`, { query: { version }, body });

export const listOrderPayments = (id: number) =>
	request<OrderPayments>('GET', `/orders/${id}/payments`);

export const orderPaymentStatus = (id: number, requestKey: string) =>
	request<PaymentStatus>('POST', `/orders/${id}/payments/status`, {
		body: { request_key: requestKey } satisfies PaymentStatusRequest
	});

export const addOrderPayment = (id: number, body: NewOrderPayment) =>
	request<OrderPayments>('POST', `/orders/${id}/payments`, { body });

export const removeOrderPayment = (id: number, paymentId: number) =>
	request<OrderPayments>('DELETE', `/orders/${id}/payments/${paymentId}`);
