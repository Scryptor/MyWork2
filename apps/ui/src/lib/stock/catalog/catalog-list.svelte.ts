import { untrack } from 'svelte';
import type { StockOfferQuery } from '$api/StockOfferQuery';
import { watchListChanges } from '#lib/api/order-events.js';
import { listStockOffers } from '#lib/api/stock-catalog.js';
import { createPagedList, PAGE_SIZE, type Page, type Paged } from '#lib/app/paged-list.svelte.js';
import { MAX_TEXT_CHARS } from '../fields.js';

export type OfferQuery = Omit<StockOfferQuery, 'limit' | 'offset'> & Paged;
export const offersPage = (q: OfferQuery, signal?: AbortSignal) =>
	listStockOffers({ limit: PAGE_SIZE, offset: 0, ...q }, signal);

/** Смена поиска или артикула сразу убирает старые действия. Уведомление
 * обновляет только загруженные страницы, не закрывая диалог правки. */
export function catalogList<Row extends { id: number }, Q extends Paged & { query?: string }>(
	query: () => Q,
	fetchPage: (q: Q, signal?: AbortSignal) => Promise<Page<Row>>,
	onrefresh?: () => void
) {
	const source = $derived.by(() => {
		const filters = query();
		return {
			filters,
			list: createPagedList(fetchPage),
			tooLong: Array.from(filters.query ?? '').length > MAX_TEXT_CHARS
		};
	});
	let waiting = $state(false);

	function refresh() {
		if (!waiting && !source.tooLong) source.list.refresh();
		onrefresh?.();
	}
	$effect(() => watchListChanges('stock', refresh));

	$effect(() => {
		const { list, filters, tooLong } = source;
		if (tooLong) return;
		const load = () => {
			waiting = false;
			list.load(filters);
		};
		waiting = !!filters.query;
		const timer = filters.query ? setTimeout(load, 200) : undefined;
		if (!timer) untrack(load);
		return () => {
			clearTimeout(timer);
			list.dispose();
		};
	});
	return {
		get list() {
			return source.list;
		},
		get tooLong() {
			return source.tooLong;
		},
		get loading() {
			return waiting || source.list.loading;
		},
		refresh,
		retry() {
			const { list, filters } = source;
			if (list.rows.length) list.loadMore();
			else list.load(filters);
		}
	};
}
