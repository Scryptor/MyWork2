import type { OrderExportQuery } from '$api/OrderExportQuery';
import type { OrderListQuery } from '$api/OrderListQuery';
import { ru } from '#lib/i18n/ru.js';
import { ApiError } from './client.js';

type OrderQuery = OrderListQuery | OrderExportQuery;
const newFilters = ['zero_expenses', 'without_master', 'without_work'] as const;

/** У списка и Excel один порядок. Сервер 0.2.2 называет неизвестный ключ только в тексте ошибки. */
export async function requestOrderView<T>(
	query: OrderQuery,
	get: (query: OrderQuery) => Promise<T>,
	signal?: AbortSignal
): Promise<T> {
	try {
		return await get(query);
	} catch (e) {
		if (!(e instanceof ApiError) || e.status !== 400 || e.code !== 'bad_request') throw e;
		signal?.throwIfAborted();
		const { sort } = query;
		if (sort && e.message.includes(`sort: unknown variant \`${sort}\``)) {
			// Только у этих двух колонок были прежние ключи. Повторяем GET один раз со всеми фильтрами.
			if (sort === 'device' || sort === 'amount') {
				const legacy = { ...query, sort: sort === 'device' ? 'brand' : 'final_price' } as const;
				return requestOrderView(legacy, get, signal);
			}
			throw new ApiError(e.status, e.code, ru.orders.updateServerForSort, e.body);
		}
		if (
			newFilters.some(
				(field) => query[field] !== undefined && e.message.includes(`unknown field \`${field}\``)
			)
		) {
			throw new ApiError(e.status, e.code, ru.orders.updateServerForFilter, e.body);
		}
		throw e;
	}
}
