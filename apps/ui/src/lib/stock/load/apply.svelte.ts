import type { StockLoadBatch } from '$api/StockLoadBatch';
import type { StockLoadInput } from '$api/StockLoadInput';
import type { StockLoadPreview } from '$api/StockLoadPreview';
import type { StockLoadResult } from '$api/StockLoadResult';
import type { StockLoadReview } from '$api/StockLoadReview';
import type { StockLoadSummary } from '$api/StockLoadSummary';
import { ApiError, currentSessionToken, errorReason } from '#lib/api/client.js';
import { getToken, sessionUserId } from '#lib/api/session.js';
import { applyStockLoad } from '#lib/api/stock-catalog.js';
import { app } from '#lib/app/context.svelte.js';
import { sessionEpoch } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { newDraftKey } from '#lib/intake/draft.js';
import { uncertainWrite } from '#lib/orders/write-context.js';

const t = ru.stock.load;
const encoder = new TextEncoder();
const bytes = (value: unknown) => encoder.encode(JSON.stringify(value)).byteLength;
const maxBytes = 1024 * 1024;
const maxRows = 500;

/** Резервируем место для наибольших возможных номеров и полного ключа в каждой части.
 * Размер строки считаем один раз, вместе с кавычками, экранированием и разделителем. */
export function splitBatches(
	preview: StockLoadPreview,
	input: StockLoadInput,
	acknowledgedImportId: number | null
): StockLoadBatch[] {
	const load_id = newDraftKey();
	const envelope = {
		load_id,
		options: input.options,
		...(acknowledgedImportId === null ? {} : { acknowledged_import_id: acknowledgedImportId })
	};
	const reserve = bytes({
		...envelope,
		request_key: load_id,
		batch_no: 50000,
		batch_count: 50000,
		rows: []
	});
	const parts: StockLoadBatch[] = [];
	let size = reserve;
	if (preview.rows.length !== input.rows.length) throw new Error(t.incomplete);
	for (const [i, line] of preview.rows.entries()) {
		const source = input.rows[i]!;
		if (source.source_row !== line.source_row) throw new Error(t.incomplete);
		if (line.status !== 'ready') continue;
		const { choice, token } = line;
		if (
			!choice ||
			!token ||
			choice.offer === 'auto' ||
			choice.stock === 'auto' ||
			choice.category === 'auto' ||
			(choice.offer === 'skip' && choice.stock === 'skip')
		)
			throw new Error(t.incomplete);
		const entry = { row: { ...source, choice }, token };
		const length = bytes(entry);
		if (length + reserve > maxBytes) throw new Error(t.batchLimit);
		let batch = parts.at(-1);
		if (!batch || batch.rows.length >= maxRows || size + length + 1 > maxBytes) {
			batch = {
				...envelope,
				request_key: newDraftKey(),
				batch_no: parts.length + 1,
				batch_count: 0,
				rows: []
			};
			parts.push(batch);
			size = reserve;
		}
		size += length + (batch.rows.length ? 1 : 0);
		batch.rows.push(entry);
	}
	for (const batch of parts) {
		batch.batch_count = parts.length;
		if (bytes(batch) > maxBytes) throw new Error(t.batchLimit);
	}
	return parts;
}

function emptySummary(): StockLoadSummary {
	return {
		selected: 0,
		insert_offers: 0,
		update_offers: 0,
		create_items: 0,
		link_existing: 0,
		skipped: 0,
		empty: 0
	};
}

function canWrite(batch: StockLoadBatch) {
	if (!app.can('stock_view')) return false;
	const create = app.can('stock_create'),
		edit = app.can('stock_edit');
	return batch.rows.every(({ row }) => {
		const { offer, stock } = row.choice!;
		return (
			(create || (offer !== 'insert' && stock !== 'create' && stock !== 'create_separate')) &&
			(edit || (typeof offer !== 'object' && typeof stock !== 'object'))
		);
	});
}

/** Обёртка API проверила номера строк и формат ID. Здесь сверяем их смысл с просмотром,
 * в том числе при создании по сохранённому предложению без правки его полей. */
function matches(
	batch: StockLoadBatch,
	checked: Map<number, StockLoadReview>,
	result: StockLoadResult
) {
	const expected = emptySummary();
	expected.selected = batch.rows.length;
	if (result.rows.length !== expected.selected) return false;
	for (const [i, { row }] of batch.rows.entries()) {
		const { offer, stock } = row.choice!;
		const existing = checked.get(row.source_row)?.offer;
		const { offer_id, item_id } = result.rows[i]!;
		if (offer === 'insert') expected.insert_offers++;
		if (typeof offer === 'object') expected.update_offers++;
		if (stock === 'create' || stock === 'create_separate') expected.create_items++;
		if (typeof stock === 'object') expected.link_existing++;
		if (existing ? offer_id !== existing.id : (offer === 'skip') !== (offer_id === null))
			return false;
		if (
			typeof stock === 'object'
				? stock.link.id !== item_id
				: (stock === 'skip') !== (item_id === null)
		)
			return false;
	}
	return (Object.keys(expected) as (keyof StockLoadSummary)[]).every(
		(k) => result.summary[k] === expected[k]
	);
}

export type CreatedItem = { id: number; name: string; sourceRow: number };

/** Один экземпляр на открытый импорт. Только подтверждённые части попадают в итог.
 * После новой проверки остатка старые цифры не сбрасываются. */
export function createLoadWriter() {
	const epoch = sessionEpoch(),
		token = getToken(),
		user = sessionUserId(),
		author = app.me.user_id;
	let disposed = false;
	let queue = $state.raw<StockLoadBatch[]>([]);
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- индекс только для проверки ответов сервера
	const checked = new Map<number, StockLoadReview>();
	let index = $state(0);
	let summary = $state.raw(emptySummary());
	// Список открывается после записи. Не копируем предыдущие части при каждой вставке.
	const created: CreatedItem[] = [];
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- проверка ответа, не состояние экрана
	const confirmedOffers = new Set<number>();
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- проверка ответа, не состояние экрана
	const confirmedItems = new Set<number>();
	let error = $state('');
	let pending = $state(false);
	let stopped = $state(false);
	let uncertain = $state(false);
	let total = $state(0);
	const current = $derived(queue[index]);

	function dispose() {
		disposed = true;
		checked.clear();
		queue = [];
		created.length = 0;
		confirmedOffers.clear();
		confirmedItems.clear();
		summary = emptySummary();
		error = '';
		uncertain = false;
	}
	function active() {
		if (disposed) return false;
		if (epoch === sessionEpoch() && app.stockCatalogSupported && app.me.user_id === author) {
			try {
				const now = currentSessionToken();
				if (now === token || (user !== null && user === sessionUserId())) return true;
			} catch {
				// Сеанс сменился в соседней вкладке.
			}
		}
		dispose();
		return false;
	}
	function accept(batch: StockLoadBatch, result: StockLoadResult) {
		if (!matches(batch, checked, result)) throw new Error(t.incomplete);
		const next = { ...summary };
		for (const k of Object.keys(next) as (keyof StockLoadSummary)[]) next[k] += result.summary[k];
		// До полной проверки части её номера не должны мешать точному повтору.
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- номера одной части
		const offers = new Set<number>();
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- позиции одной части
		const items = new Map<number, CreatedItem>();
		for (const [i, { row }] of batch.rows.entries()) {
			const { offer, stock } = row.choice!;
			const { offer_id, item_id } = result.rows[i]!;
			if (offer === 'insert') {
				if (offer_id === null || confirmedOffers.has(offer_id) || offers.has(offer_id))
					throw new Error(t.incomplete);
				offers.add(offer_id);
			}
			if (stock === 'create' || stock === 'create_separate') {
				if (item_id === null || confirmedItems.has(item_id) || items.has(item_id))
					throw new Error(t.incomplete);
				items.set(item_id, {
					id: item_id,
					sourceRow: row.source_row,
					name: checked.get(row.source_row)?.item_name ?? row.name.trim()
				});
			}
		}
		for (const id of offers) confirmedOffers.add(id);
		for (const item of items.values()) {
			confirmedItems.add(item.id);
			created.push(item);
		}
		summary = next;
		index++;
		uncertain = false;
	}
	async function run() {
		pending = true;
		error = '';
		try {
			while (current && active()) {
				const batch = current;
				if (!canWrite(batch)) {
					error = t.lostAccess;
					break;
				}
				const result = await applyStockLoad(batch);
				if (!active()) return;
				accept(batch, result);
				if (stopped) break;
			}
		} catch (e) {
			if (!active()) return;
			// Размер, автора и права сервер проверяет до поиска сохранённого результата.
			// Повторный отказ на этом этапе ничего не говорит о первом запросе.
			const stale =
				e instanceof ApiError &&
				e.status === 422 &&
				e.body?.fields?.some(
					(field) => field.code === 'stale' || field.field === 'acknowledged_import_id'
				);
			uncertain = uncertainWrite(e) || (uncertain && !stale);
			error = e instanceof ApiError && e.status === 413 ? t.batchLimit : errorReason(e);
		} finally {
			pending = false;
		}
	}
	function remaining() {
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- снимок номеров для одной проверки остатка
		return new Set(queue.slice(index).flatMap((b) => b.rows.map(({ row }) => row.source_row)));
	}
	return {
		get pending() {
			return pending;
		},
		get uncertain() {
			return uncertain;
		},
		get done() {
			return summary.selected;
		},
		get total() {
			return total;
		},
		get summary() {
			return summary;
		},
		get created() {
			return created;
		},
		get stopped() {
			return stopped && !!current;
		},
		get error() {
			return error;
		},
		get current() {
			return current;
		},
		get remaining() {
			return remaining();
		},
		async start(parts: StockLoadBatch[], preview?: StockLoadPreview) {
			if (pending || uncertain || !parts.length || !active()) return;
			if (queue.length) {
				if (!current || queue[0]!.load_id === parts[0]!.load_id) return;
				const rest = remaining();
				if (parts.some((b) => b.rows.some(({ row }) => !rest.has(row.source_row)))) return;
			}
			checked.clear();
			if (preview) for (const r of preview.rows) if (r.choice) checked.set(r.source_row, r);
			queue = $state.snapshot(parts);
			index = 0;
			stopped = false;
			total = summary.selected + parts.reduce((n, b) => n + b.rows.length, 0);
			await run();
		},
		stopAfterBatch() {
			if (pending) stopped = true;
		},
		async retry() {
			if (!pending && uncertain && active()) await run();
		},
		dispose,
		active
	};
}
export type LoadWriter = ReturnType<typeof createLoadWriter>;
