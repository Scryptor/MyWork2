import type { StockLoadBatchRow } from '$api/StockLoadBatchRow';
import type { StockLoadChoice } from '$api/StockLoadChoice';
import type { StockLoadInput } from '$api/StockLoadInput';
import type { StockLoadOptions } from '$api/StockLoadOptions';
import type { StockLoadPreview } from '$api/StockLoadPreview';
import type { StockLoadRow } from '$api/StockLoadRow';
import { ApiError, errorReason } from '#lib/api/client.js';
import { previewStockLoad } from '#lib/api/stock-catalog.js';
import { normalizeSearch } from '#lib/format/search.js';
import { ru } from '#lib/i18n/ru.js';
import { replaceCell } from './mapping.js';
import {
	automatic,
	canSelectTogether,
	explicitlySkipped,
	included,
	selected,
	skip,
	summaryOf,
	toggleChoice,
	unresolved,
	withChoice,
	type LoadTarget,
	type ReviewLine
} from './decisions.js';

export type ReviewFilter = 'all' | 'selected' | 'skipped';
export type CheckedLoad = {
	options: StockLoadOptions;
	rows: StockLoadBatchRow[];
	preview: StockLoadPreview;
	input: StockLoadInput;
	emptyRows: number;
};
const maxBytes = 16 * 1024 * 1024;
export const pageSize = 100;

function validPreview(input: StockLoadInput, result: StockLoadPreview) {
	return (
		result?.rows?.length === input.rows.length &&
		result.rows.every((review, i) => {
			if (review.source_row !== input.rows[i]?.source_row) return false;
			const choice = review.choice;
			if (review.status !== 'ready') return !choice && !review.token;
			return (
				!!review.token &&
				!!choice &&
				!review.errors?.length &&
				choice.stock !== 'auto' &&
				choice.offer !== 'auto' &&
				choice.category !== 'auto' &&
				(choice.stock !== 'skip' || choice.offer !== 'skip')
			);
		})
	);
}

const searchText = (row: StockLoadRow, catalog: boolean) =>
	normalizeSearch(catalog ? row.name + ' ' + (row.sku ?? '') : row.name);

function withoutSku(row: StockLoadRow) {
	if (!row.sku && !row.cells?.some((c) => c.field === 'sku')) return row;
	const next = replaceCell(row, 'sku', '');
	if (row.choice) next.choice = row.choice;
	return next;
}

function choiceForTargets(
	choice: StockLoadChoice | undefined,
	before: StockLoadOptions,
	after: StockLoadOptions,
	newIdentity: boolean
): StockLoadChoice | undefined {
	if (!choice) return;
	if (!newIdentity && before.stock === after.stock) return choice;
	const skipped =
		(!before.catalog || choice.offer === 'skip') && (!before.stock || choice.stock === 'skip');
	if (newIdentity) {
		// Связь, замена полей и создание по сохранённым данным относятся к прежнему предложению.
		if (skipped) return skip;
		const offer = before.catalog && after.catalog && choice.offer === 'skip' ? 'skip' : 'auto';
		const stock = before.stock && after.stock && choice.stock === 'skip' ? 'skip' : 'auto';
		const category = before.stock && after.stock && stock !== 'skip' ? choice.category : 'auto';
		if (offer === 'auto' && stock === 'auto' && category === 'auto') return;
		return { offer, stock, category };
	}
	return {
		offer: choice.offer,
		stock: after.stock && !skipped ? 'auto' : 'skip',
		category: 'auto',
		...(choice.confirm_numeric_sku ? { confirm_numeric_sku: true } : {})
	};
}

/** Вне видимой страницы остаются обычные объекты. Меняем только затронутые строки,
 * при общем выборе один раз проходим по всему набору. */
export function createLoadReview() {
	let lines = $state.raw<ReviewLine[]>([]);
	let checked = $state.raw<StockLoadPreview>();
	let input = $state.raw<StockLoadInput>();
	let pendingOptions: StockLoadOptions | undefined;
	let emptyRows = $state(0);
	let pending = $state(false);
	let needsCheck = $state(false);
	let error = $state('');
	let search = $state('');
	let filter = $state<ReviewFilter>('all');
	let page = $state(0);
	let request: AbortController | undefined;
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- служебный индекс для перехода, не участвует в отрисовке
	const positions = new Map<number, number>();

	const summary = $derived(summaryOf(lines, emptyRows));
	const firstError = $derived(
		lines.find((line) => unresolved(line, input!.options))?.row.source_row
	);
	const filtered = $derived.by(() => {
		const terms = normalizeSearch(search).split(' ').filter(Boolean);
		if (filter === 'all' && !terms.length) return lines;
		return lines.filter(
			(line) =>
				(filter === 'all' || (filter === 'selected') === included(line)) &&
				terms.every((term) => line.searchText.includes(term))
		);
	});
	const lastPage = $derived(Math.max(0, Math.ceil(filtered.length / pageSize) - 1));
	const current = $derived(Math.min(page, lastPage));
	const visible = $derived(filtered.slice(current * pageSize, (current + 1) * pageSize));
	const numericSkus = $derived.by(() => {
		const options = input?.options;
		if (!options?.catalog) return [];
		return filtered.filter(
			(line) =>
				!line.corrected &&
				!line.changed &&
				!line.requested?.confirm_numeric_sku &&
				!explicitlySkipped(line, options) &&
				line.review.errors?.some(
					(error) => error.field === 'sku' && error.code === 'confirm_number'
				) &&
				line.row.cells?.some((cell) => cell.field === 'sku' && cell.kind === 'number')
		);
	});

	function cancel() {
		request?.abort();
		request = undefined;
		pending = false;
	}
	function reset() {
		cancel();
		lines = [];
		checked = undefined;
		input = undefined;
		pendingOptions = undefined;
		positions.clear();
		needsCheck = false;
		emptyRows = 0;
		error = search = '';
		filter = 'all';
		page = 0;
	}

	function changed(next: ReviewLine[]) {
		cancel();
		error = '';
		needsCheck = true;
		lines = next;
	}
	function changeOne(sourceRow: number, change: (line: ReviewLine) => ReviewLine) {
		const i = positions.get(sourceRow);
		if (i === undefined) return;
		const line = lines[i]!;
		const next = change(line);
		if (line !== next) changed(lines.with(i, next));
	}

	function selectFiltered(target: LoadTarget, enabled: boolean) {
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- временное множество для одного прохода по массиву
		const matching = new Set(filtered);
		let touched = false;
		const next = lines.map((line) => {
			if (!matching.has(line) || !canSelectTogether(line, target)) return line;
			const choice = toggleChoice(line, target, enabled);
			touched ||= choice !== line;
			return choice;
		});
		if (touched) changed(next);
	}

	function confirmNumericSkus() {
		if (!numericSkus.length) return;
		const next = lines.slice();
		for (const line of numericSkus) {
			// Подтверждение кода не является ручным выбором предложения или позиции.
			const choice = { ...(line.requested ?? automatic), confirm_numeric_sku: true };
			next[positions.get(line.row.source_row)!] = { ...line, requested: choice, choice };
		}
		changed(next);
	}

	function bulk(target: LoadTarget) {
		let count = 0,
			marked = 0;
		for (const line of filtered) {
			if (canSelectTogether(line, target)) count++;
			if (selected(line, target)) marked++;
		}
		return {
			count,
			checked: count > 0 && count === marked,
			indeterminate: marked > 0 && marked < count
		};
	}

	async function check(next?: StockLoadInput, empty = 0): Promise<boolean> {
		if (next) {
			reset();
			input = next;
			emptyRows = empty;
		}
		if (!input) return false;
		cancel();
		const signal = (request = new AbortController()).signal;
		pending = needsCheck = true;
		error = '';
		const before = input.options;
		const options = pendingOptions ?? before;
		const newIdentity =
			before.catalog !== options.catalog ||
			normalizeSearch(before.supplier) !== normalizeSearch(options.supplier);
		// До запроса храним код в исходной строке, включая исправления и вид ячейки Excel.
		// На склад без справочника отправляем только применимые поля.
		const rows = lines.length
			? lines.map(({ row, requested }) => {
					const choice = choiceForTargets(requested, before, options, newIdentity);
					return choice ? { ...row, choice } : row;
				})
			: input.rows;
		const body = { options, rows: options.catalog ? rows : rows.map(withoutSku) };
		try {
			if (new TextEncoder().encode(JSON.stringify(body)).byteLength > maxBytes) {
				error = ru.stock.load.previewLimit;
				return false;
			}
			const reply = await previewStockLoad(body, signal);
			if (signal.aborted) return false;
			if (!validPreview(body, reply)) {
				error = ru.stock.load.incomplete;
				return false;
			}
			positions.clear();
			let stale = false;
			lines = reply.rows.map((review, i): ReviewLine => {
				const old = lines[i];
				const source = body.rows[i]!;
				const row = old?.row ?? rows[i]!;
				positions.set(row.source_row, i);
				// Ручную привязку или замену полей нельзя подтвердить за другую версию предложения.
				// Ответ с конфликтом может сохранить offer, уже не выдавая choice.
				// Подтверждение числового кода ещё не привязано к версии предложения.
				const decision = source.choice;
				const changed = !!(
					old &&
					!newIdentity &&
					decision &&
					((decision.offer !== 'auto' && decision.offer !== 'skip') ||
						(decision.stock !== 'auto' && decision.stock !== 'skip')) &&
					!old.corrected &&
					(old.review.offer?.id !== review.offer?.id ||
						old.review.offer?.version !== review.offer?.version)
				);
				stale ||= changed;
				return {
					row,
					original: old?.original ?? row,
					review,
					choice: changed ? undefined : review.choice,
					requested: changed
						? decision?.confirm_numeric_sku
							? { ...skip, confirm_numeric_sku: true }
							: skip
						: source.choice,
					changed,
					manualOffer: !newIdentity && old?.manualOffer,
					manualStock: !newIdentity && old?.manualStock,
					searchText:
						old && before.catalog === options.catalog
							? old.searchText
							: searchText(row, options.catalog)
				};
			});
			checked = reply;
			input = body;
			pendingOptions = undefined;
			needsCheck = stale;
			return true;
		} catch (e) {
			if (!signal.aborted)
				error =
					e instanceof ApiError && e.status === 413 ? ru.stock.load.previewLimit : errorReason(e);
			return false;
		} finally {
			if (!signal.aborted) pending = false;
		}
	}

	function confirmedRows(): StockLoadBatchRow[] {
		if (!input || !checked || needsCheck || pending || error) return [];
		const result: StockLoadBatchRow[] = [];
		for (const [i, { review }] of lines.entries()) {
			if (review.choice && review.token)
				result.push({ row: { ...input.rows[i]!, choice: review.choice }, token: review.token });
		}
		return result;
	}

	return {
		get visible() {
			return visible;
		},
		get filtered() {
			return filtered;
		},
		get numericSkus() {
			return numericSkus;
		},
		get summary() {
			return summary;
		},
		get total() {
			return lines.length;
		},
		get firstError() {
			return firstError;
		},
		get pending() {
			return pending;
		},
		get needsCheck() {
			return needsCheck;
		},
		get preview() {
			return checked;
		},
		get input() {
			return input;
		},
		get error() {
			return error;
		},
		get page() {
			return current;
		},
		get lastPage() {
			return lastPage;
		},
		set page(value: number) {
			page = Math.max(0, Math.min(value, lastPage));
		},
		get search() {
			return search;
		},
		set search(value: string) {
			search = value;
			page = 0;
		},
		get filter() {
			return filter;
		},
		set filter(value: ReviewFilter) {
			filter = value;
			page = 0;
		},
		jumpTo(sourceRow: number) {
			const index = positions.get(sourceRow);
			if (index === undefined) return;
			search = '';
			filter = 'all';
			page = Math.floor(index / pageSize);
		},
		/** После частичной записи сохраняем исправления и ручные решения только у остатка.
		 * Сверка новой версии предложения по-прежнему идёт с предыдущей проверкой. */
		keepRemaining(numbers: ReadonlySet<number>) {
			if (!input) return;
			// После первой части записанное предложение становится похожим для оставшихся.
			// Сохраняем согласованное добавление, совпадения склада проверяем заново.
			changed(
				lines
					.filter(({ row }) => numbers.has(row.source_row))
					.map((line): ReviewLine => {
						if (
							line.review.choice?.offer !== 'insert' ||
							(line.requested && line.requested.offer !== 'auto')
						)
							return line;
						return { ...line, requested: { ...(line.requested ?? automatic), offer: 'insert' } };
					})
			);
			input = { ...input, rows: input.rows.filter((row) => numbers.has(row.source_row)) };
			positions.clear();
			lines.forEach((line, i) => positions.set(line.row.source_row, i));
			if (checked) checked = { ...checked, rows: lines.map((l) => l.review) };
			emptyRows = 0;
			page = 0;
			filter = 'all';
			search = '';
		},
		updateOptions(options: StockLoadOptions) {
			if (!input) return;
			// Применяем настройки один раз при проверке, даже если поставщика набирают вручную.
			pendingOptions = options;
			changed(lines);
		},
		check,
		cancel,
		reset,
		bulk,
		selectFiltered,
		confirmNumericSkus,
		confirmedRows,
		choose(sourceRow: number, choice: StockLoadChoice) {
			changeOne(sourceRow, (line) => withChoice(line, choice));
		},
		toggle(sourceRow: number, target: LoadTarget, enabled: boolean) {
			changeOne(sourceRow, (line) => toggleChoice(line, target, enabled));
		},
		correct(sourceRow: number, row: StockLoadRow) {
			if (row.source_row !== sourceRow) return;
			changeOne(sourceRow, (line) => ({
				row,
				original: line.original,
				review: line.review,
				corrected: true,
				searchText: searchText(row, !!input?.options.catalog)
			}));
		},
		selection(): CheckedLoad | undefined {
			const rows = confirmedRows();
			if (!input || !checked || !rows.length) return;
			return { options: input.options, rows, input, preview: checked, emptyRows };
		}
	};
}
export type LoadReview = ReturnType<typeof createLoadReview>;
