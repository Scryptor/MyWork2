import type { Order } from '$api/Order';
import type { OrderPatch } from '$api/OrderPatch';
import { ApiError } from '#lib/api/client.js';
import { updateOrder } from '#lib/api/orders.js';
import { ru } from '#lib/i18n/ru.js';
import { unsavedText } from './actions.svelte.js';
import type { OrderEditor } from './editor.svelte.js';
import { sameValue } from './merge.js';

export interface DatesBase {
	order: Order;
	foreignRevision: number;
}

export function datesBase(editor: OrderEditor): DatesBase {
	return { order: editor.order, foreignRevision: editor.foreignRevision };
}

/** У диалога и карандаша одна очередь. Устаревший выбор нельзя повторять на новой версии. */
export async function saveOrderDates(
	editor: OrderEditor,
	base: DatesBase,
	patch: Pick<OrderPatch, 'received_at' | 'issued_at' | 'status_date'>
) {
	if (!(await editor.flush())) throw new ApiError(422, 'validation', unsavedText(editor), null);
	const current = editor.order;
	if (
		base.order.id !== current.id ||
		base.foreignRevision !== editor.foreignRevision ||
		base.order.received_at !== current.received_at ||
		base.order.issued_at !== current.issued_at ||
		!sameValue(base.order.status_dates, current.status_dates)
	) {
		throw new ApiError(409, 'conflict', ru.order.dates.stale, null);
	}
	await editor.run((version) => updateOrder(current.id, version, patch), {
		expectedVersion: current.version
	});
}
