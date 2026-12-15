import type { Order } from '$api/Order';
import type { OrderPatch } from '$api/OrderPatch';
import { ApiError } from '#lib/api/client.js';
import { updateOrder } from '#lib/api/orders.js';
import { ru } from '#lib/i18n/ru.js';
import { unsavedText } from './actions.svelte.js';
import type { OrderEditor } from './editor.svelte.js';

/** У диалога и карандаша одна очередь. Устаревший выбор нельзя повторять на новой версии. */
export async function saveOrderDates(
	editor: OrderEditor,
	base: Order,
	patch: Pick<OrderPatch, 'received_at' | 'issued_at' | 'status_date'>
) {
	if (!(await editor.flush())) throw new ApiError(422, 'validation', unsavedText(editor), null);
	if (base.id !== editor.order.id || base.version !== editor.order.version) {
		throw new ApiError(409, 'conflict', ru.order.dates.stale, null);
	}
	await editor.run((version) => updateOrder(base.id, version, patch), {
		expectedVersion: base.version
	});
}
