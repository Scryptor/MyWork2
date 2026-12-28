// A list the server gives page by page (orders, clients). Each `load` aborts what is on its way;
// `loadMore` adds a page as a new array (the table asks for more once per array); a row changed here is
// updated in place and stays even if it no longer fits the view, so the list does not jump under the
// hand — the next load leaves it out.
import { ApiError } from '#lib/api/client.js';
import { ru } from '#lib/i18n/ru.js';

/** Rows asked for at a time. */
export const PAGE_SIZE = 100;

/** The paging fields every list query of the API has. */
export interface Paged {
	limit?: number;
	offset?: number;
}

export interface Page<Row> {
	items: Row[];
	total: number;
}

const isAbort = (e: unknown) => e instanceof DOMException && e.name === 'AbortError';
const asApiError = (e: unknown) =>
	e instanceof ApiError ? e : new ApiError(0, 'internal', ru.api.failed, null);

export interface PagedList<Row, Q> {
	readonly rows: Row[];
	readonly total: number;
	readonly loading: boolean;
	readonly error: ApiError | null;
	/**
	 * The first page of a view. The rows of the last view stay until it comes; when it fails they go,
	 * since they are not what was asked for.
	 */
	load(q: Q): void;
	/** The next page; after a failure it may be asked again, the rows that came stay. */
	loadMore(): void;
	/** Перечитать загруженные страницы по текущему запросу в фоне. */
	refresh(): void;
	/** Добавить ожидаемую новую строку сверху, сверив порядок и итог с сервером. */
	refreshFirst(id: number): void;
	/** Список закрыт: отменить запросы и отложенные повторы. */
	dispose(): void;
	/**
	 * The row of this id as `change` makes it; `change` gives undefined to leave it as it is (an older
	 * answer). A row not in the list is not added.
	 */
	update(id: number, change: (row: Row) => Row | undefined): void;
}

export function createPagedList<Row extends { id: number }, Q extends Paged>(
	fetchPage: (q: Q, signal?: AbortSignal) => Promise<Page<Row>>,
	/** Проверка до удаления повторов. При несовместимых страницах повторяем с начала. */
	validatePage?: (page: Page<Row>, previous?: Page<Row>) => ApiError | null
): PagedList<Row, Q> {
	let rows = $state.raw<Row[]>([]);
	let total = $state(0);
	let loading = $state(false);
	let error = $state.raw<ApiError | null>(null);
	let query = {} as Q;
	let controller: AbortController | null = null;

	let background: AbortController | null = null;
	let refreshPending = false;
	let retry: ReturnType<typeof setTimeout> | undefined;
	let retryDelay = 1000;

	function cancelBackground() {
		clearTimeout(retry);
		retry = undefined;
		background?.abort();
		background = null;
	}

	async function refreshWhenIdle(expectedFirst?: number) {
		if (!refreshPending || controller || background || retry !== undefined) return;
		refreshPending = false;
		const mine = new AbortController();
		background = mine;
		const previousCount = rows.length;
		const previousTotal = total;
		const previousLast = rows.at(-1)?.id;
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- временный результат, в состояние попадёт готовый массив
		const updated = new Map<number, Row>();
		let wanted = Math.max(PAGE_SIZE, previousCount);
		let offset = 0;
		try {
			// После приёма новый клиент обычно первый. При смене сортировки, одновременных
			// записях или совпадении времени до секунды порядок определяет сервер.
			if (expectedFirst !== undefined) {
				const page = await fetchPage({ ...query, limit: 1, offset: 0 }, mine.signal);
				if (mine.signal.aborted) return;
				const first = page.items[0];
				if (first?.id === expectedFirst && page.total === previousTotal + 1) {
					rows = [first, ...rows];
					total = page.total;
					return;
				}
				// Весь результат фильтра уже на экране, новый клиент в него не попал.
				if (
					page.total === previousTotal &&
					previousTotal === previousCount &&
					first?.id !== expectedFirst
				)
					return;
			}
			let newTotal: number;
			do {
				// Больше 500 строк за один запрос ядро не допускает.
				const limit = Math.min(500, wanted - offset);
				const page = await fetchPage({ ...query, limit, offset }, mine.signal);
				if (mine.signal.aborted) return;
				for (const row of page.items) updated.set(row.id, row);
				offset += page.items.length;
				newTotal = page.total;
				if (page.items.length < limit || offset >= newTotal) break;
				// Новый заказ мог сдвинуть отмеченные строки за прежнюю нижнюю границу.
				if (previousLast !== undefined && !updated.has(previousLast)) {
					wanted = Math.max(wanted, previousCount + newTotal - previousTotal);
				} else if (previousCount === previousTotal && previousLast !== undefined) {
					// В полностью открытом списке покажется и приём, отсортированный в конец.
					wanted = Math.max(wanted, Math.min(newTotal, previousCount + PAGE_SIZE));
				}
			} while (offset < wanted);
			rows = [...updated.values()];
			total = newTotal;
			error = null;
			retryDelay = 1000;
		} catch (e) {
			if (mine.signal.aborted) return;
			if (e instanceof ApiError && (e.status === 401 || e.status === 403)) {
				rows = [];
				total = 0;
				error = e;
				refreshPending = false;
				return;
			}
			if (e instanceof ApiError && (e.status === 0 || e.status >= 500)) {
				refreshPending = true;
				retry = setTimeout(() => {
					retry = undefined;
					void refreshWhenIdle();
				}, retryDelay);
				retryDelay = Math.min(retryDelay * 2, 30_000);
			}
		} finally {
			if (background === mine) {
				background = null;
				void refreshWhenIdle();
			}
		}
	}

	function request(offset: number, done: (p: Page<Row>) => void, failed: () => void) {
		controller?.abort();
		const mine = new AbortController();
		controller = mine;
		loading = true;
		error = null;
		fetchPage({ ...query, limit: PAGE_SIZE, offset }, mine.signal).then(
			(page) => {
				if (controller !== mine) return;
				controller = null;
				loading = false;
				const problem = validatePage?.(page, offset ? { items: rows, total } : undefined);
				if (problem) {
					rows = [];
					total = 0;
					error = problem;
				} else done(page);
				void refreshWhenIdle();
			},
			(e: unknown) => {
				if (controller !== mine || isAbort(e)) return;
				controller = null;
				loading = false;
				error = asApiError(e);
				failed();
				void refreshWhenIdle();
			}
		);
	}

	return {
		get rows() {
			return rows;
		},
		get total() {
			return total;
		},
		get loading() {
			return loading;
		},
		get error() {
			return error;
		},
		load(q) {
			cancelBackground();
			refreshPending = false;
			retryDelay = 1000;
			query = { ...q };
			request(
				0,
				(page) => {
					rows = page.items;
					total = page.total;
				},
				() => {
					rows = [];
					total = 0;
				}
			);
		},
		loadMore() {
			if (loading || rows.length >= total) return;
			if (background) refreshPending = true;
			cancelBackground();
			request(
				rows.length,
				(page) => {
					// A row that moved between pages is not shown twice.
					const known = rows.map((r) => r.id);
					rows = [...rows, ...page.items.filter((r) => !known.includes(r.id))];
					total = page.total;
				},
				() => {}
			);
		},
		refresh() {
			refreshPending = true;
			void refreshWhenIdle();
		},
		refreshFirst(id) {
			refreshPending = true;
			void refreshWhenIdle(id);
		},
		dispose() {
			cancelBackground();
			refreshPending = false;
			controller?.abort();
			controller = null;
		},
		update(id, change) {
			const at = rows.findIndex((r) => r.id === id);
			const row = rows[at];
			if (row === undefined) return;
			const next = change(row);
			if (next === undefined) return;
			rows = rows.with(at, next);
			// Ответ фонового запроса, начатого до местной записи, уже устарел.
			if (background) {
				cancelBackground();
				refreshPending = true;
				void refreshWhenIdle();
			}
		}
	};
}
