import type { Order } from '$api/Order';
import type { OrderListItem } from '$api/OrderListItem';
import { ApiError, errorReason } from '#lib/api/client.js';
import { deleteOrder, getOrder, listOrderPayments } from '#lib/api/orders.js';
import { listOrderParts } from '#lib/api/stock.js';
import { app } from '#lib/app/context.svelte.js';
import { isConflict } from '#lib/app/entity-editor.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import { runBulk } from './bulk.js';
import { emitOrderChanged } from './events.js';
import { sameValue } from './merge.js';
import type { OrderPartsState } from './parts.svelte.js';
import type { OrderPaymentsState } from './payments.svelte.js';
import { writeContext } from './write-context.js';

const t = ru.order.deletion;

export function canDeleteOrder(order: Pick<Order, 'deleted_at' | 'settlement'>) {
	return (
		order.deleted_at === null && order.settlement?.kind !== 'buyout' && app.can('orders_delete')
	);
}

export const deletionConflict = () => new ApiError(409, 'conflict', t.changed, null);

type Details = Pick<OrderPaymentsState, 'paid' | 'prepayment' | 'payments' | 'orderVersion'> &
	Pick<OrderPartsState, 'parts'>;
export type DeletePreview = Pick<Details, 'paid' | 'prepayment' | 'parts'>;

/** Платежи и склад меняются независимо от версии заказа. Сверяем их повторно перед DELETE. */
export async function prepareOrderDelete(
	{ id, version }: Pick<Order, 'id' | 'version'>,
	load: () => Promise<Details>,
	active: () => boolean
) {
	async function read() {
		if (!active()) throw deletionConflict();
		const data = await load();
		if (!active() || data.orderVersion !== version) throw deletionConflict();
		return data;
	}
	const shown = await read();
	return {
		...shown,
		confirm: async () => {
			if (!sameValue(shown, await read())) throw deletionConflict();
			await deleteOrder(id, {
				version,
				expected_paid: shown.paid,
				expected_part_ids: shown.parts.map((part) => part.id)
			});
		}
	};
}

/** Проверка из списка не должна менять суммы в открытых заказах. */
async function loadDetails(id: number): Promise<Details> {
	const [sums, stock] = await Promise.all([listOrderPayments(id), listOrderParts(id)]);
	if (
		!Array.isArray(sums?.payments) ||
		typeof sums.paid !== 'number' ||
		typeof sums.prepayment !== 'number' ||
		!Array.isArray(stock?.parts)
	)
		throw new ApiError(0, 'internal', ru.api.failed, null);
	return {
		orderVersion: sums.order_version,
		paid: sums.paid,
		prepayment: sums.prepayment,
		payments: sums.payments,
		parts: stock.parts
	};
}

/** Подтверждение относится к выбранным строкам, даже если список обновился в фоне. */
export async function prepareSelectedDelete(
	items: readonly OrderListItem[],
	current: () => boolean
) {
	const context = writeContext(() => current() && app.can('orders_delete'));
	const rows = new Map<number, Awaited<ReturnType<typeof prepareOrderDelete>> & { order: Order }>();
	for (const item of items) {
		const { id } = item;
		try {
			if (!context.active() || !canDeleteOrder(item)) throw deletionConflict();
			const [order, shown] = await Promise.all([
				getOrder(id),
				prepareOrderDelete(item, () => loadDetails(id), context.active)
			]);
			if (
				!context.active() ||
				order.version !== item.version ||
				order.client_id !== item.client_id ||
				!canDeleteOrder(order)
			)
				throw deletionConflict();
			rows.set(id, { order, ...shown });
		} catch (e) {
			if (items.length === 1) throw e;
			throw new ApiError(422, 'validation', ru.bulk.failure(id, errorReason(e)), null);
		}
	}
	async function remove({ id }: Pick<Order, 'id'>) {
		const row = rows.get(id)!;
		try {
			await row.confirm();
		} catch (e) {
			if (items.length > 1 && isConflict(e))
				throw new ApiError(409, 'conflict', t.bulkChanged, null);
			throw e;
		}
		return row.order;
	}
	return {
		rows,
		confirm: () =>
			runBulk(items, remove, {
				retryConflicts: false,
				emit: (order) => {
					if (context.active()) emitOrderChanged(order, 'deleted');
				}
			})
	};
}
