import type { StockLoadChoice } from '$api/StockLoadChoice';
import type { StockLoadOptions } from '$api/StockLoadOptions';
import type { StockLoadReview } from '$api/StockLoadReview';
import type { StockLoadRow } from '$api/StockLoadRow';
import type { StockLoadSummary } from '$api/StockLoadSummary';

export type LoadTarget = 'offer' | 'stock';
export type ReviewLine = {
	original: StockLoadRow;
	row: StockLoadRow;
	review: StockLoadReview;
	/** Ручной запрос хранится отдельно. Например, сервер разрешает auto в конкретную категорию. */
	requested?: StockLoadChoice;
	/** Решение из ответа либо видимые отметки до следующей проверки. */
	choice?: StockLoadChoice;
	searchText: string;
	corrected?: boolean;
	changed?: boolean;
	/** Снятое вручную спорное решение разрешается только из раскрытой строки. */
	manualOffer?: boolean;
	manualStock?: boolean;
};

export const automatic: StockLoadChoice = { offer: 'auto', stock: 'auto', category: 'auto' };
export const skip: StockLoadChoice = { offer: 'skip', stock: 'skip', category: 'auto' };
export function selected(line: ReviewLine, target: LoadTarget): boolean {
	const action = line.choice?.[target];
	return !!action && action !== 'auto' && action !== 'skip';
}
export const included = (line: ReviewLine) => selected(line, 'offer') || selected(line, 'stock');

export function explicitlySkipped(line: ReviewLine, options: StockLoadOptions): boolean {
	const choice = line.requested;
	return (
		!!choice &&
		(!options.catalog || choice.offer === 'skip') &&
		(!options.stock || choice.stock === 'skip')
	);
}

export function unresolved(line: ReviewLine, options: StockLoadOptions): boolean {
	if (line.changed) return true;
	const { review } = line;
	return (
		(!!review.errors?.length || review.status === 'invalid' || review.status === 'conflict') &&
		!line.corrected &&
		line.choice === review.choice &&
		!explicitlySkipped(line, options)
	);
}

export function editable(line: ReviewLine): StockLoadChoice {
	return {
		...(line.choice ?? line.requested ?? skip),
		category: line.requested?.category ?? 'auto'
	};
}

export function canToggle(line: ReviewLine, target: LoadTarget): boolean {
	if (selected(line, target)) return true;
	const { review: r } = line;
	if (line.corrected || line.changed || r.errors?.length || !r.allowed) return false;
	if (target === 'offer') return r.allowed.includes('insert') && !r.similar;
	return (
		r.allowed.includes('create') && !r.matches && !r.similar && !r.differences && !line.manualStock
	);
}

export function canSelectTogether(line: ReviewLine, target: LoadTarget): boolean {
	if (selected(line, target)) return true;
	if (target === 'offer' ? line.manualOffer : line.manualStock) return false;
	return canToggle(line, target);
}

export function withChoice(line: ReviewLine, choice: StockLoadChoice): ReviewLine {
	const disputed = !!line.review.conflict_with;
	const manualOffer =
		line.manualOffer || disputed || !!line.review.similar || !!line.review.differences;
	const manualStock =
		line.manualStock ||
		disputed ||
		line.choice?.stock === 'create_separate' ||
		typeof line.choice?.stock === 'object' ||
		line.choice?.use_saved;
	return { ...line, choice, requested: choice, changed: false, manualOffer, manualStock };
}

/** Снятие нового предложения оставляет отдельную карточку. Связи без предложения нет. */
export function toggleChoice(line: ReviewLine, target: LoadTarget, enabled: boolean): ReviewLine {
	if (selected(line, target) === enabled || !canToggle(line, target)) return line;
	const next = editable(line);
	if (target === 'offer') {
		next.offer = enabled ? 'insert' : 'skip';
		if (
			!enabled &&
			((!line.review.offer && typeof next.stock === 'object') ||
				(line.review.differences && typeof next.stock !== 'object'))
		)
			next.stock = 'skip';
	} else next.stock = enabled ? 'create' : 'skip';
	if (next.stock === 'skip') delete next.use_saved;
	return withChoice(line, next);
}

export function summaryOf(lines: ReviewLine[], emptyRows: number): StockLoadSummary {
	const counts = {
		selected: 0,
		insert_offers: 0,
		update_offers: 0,
		create_items: 0,
		link_existing: 0,
		skipped: emptyRows,
		empty: emptyRows
	};
	for (const line of lines) {
		if (included(line)) counts.selected++;
		else counts.skipped++;
		if (line.review.status === 'empty') counts.empty++;
		const c = line.choice;
		if (c?.offer === 'insert') counts.insert_offers++;
		if (typeof c?.offer === 'object') counts.update_offers++;
		if (c?.stock === 'create' || c?.stock === 'create_separate') counts.create_items++;
		if (typeof c?.stock === 'object') counts.link_existing++;
	}
	return counts;
}
