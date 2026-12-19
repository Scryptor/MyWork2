import type { StockOffer } from '$api/StockOffer';
import type { StockOfferPatch } from '$api/StockOfferPatch';
import { listStockOffers } from '#lib/api/stock-catalog.js';
import { normalizeSearch } from '#lib/format/search.js';
import { ru } from '#lib/i18n/ru.js';
import { linkText, offerFields, offerPrice, textFields } from './offer-text.js';

export function offerPatch(original: StockOffer, draft: StockOffer) {
	const patch: StockOfferPatch = {};
	for (const field of textFields) {
		const value = draft[field].trim();
		if (value !== original[field]) patch[field] = value;
	}
	if (draft.price !== original.price) patch.price = draft.price;
	return patch;
}

export function changedFields(before: StockOffer, after: StockOffer) {
	const lines: string[] = [];
	function difference(label: string, from: string, to: string) {
		if (from !== to) lines.push(label + ' · ' + (from || '—') + ' → ' + (to || '—'));
	}
	for (const field of textFields) difference(offerFields[field], before[field], after[field]);
	difference(ru.stock.catalog.price, offerPrice(before.price), offerPrice(after.price));
	if (before.hidden !== after.hidden)
		lines.push(after.hidden ? 'Предложение скрыто' : 'Предложение возвращено в справочник');
	const status = (row: StockOffer) =>
		row.link.kind === 'free'
			? 'Без связи'
			: row.link.kind === 'live'
				? ru.stock.article(row.link.id) + ' · ' + row.link.display_name
				: linkText(row);
	difference('Связь', status(before), status(after));
	return lines;
}

/** Поиск ставит в начало точный артикул и затем точное имя без артикула. */
export async function matchingOffer(row: StockOffer, signal: AbortSignal) {
	const supplier = row.supplier.trim();
	const sku = row.sku.trim();
	const query = sku || row.name.trim();
	const page = await listStockOffers(
		{ supplier, query, hidden: row.hidden, limit: 2, offset: 0 },
		signal
	);
	signal.throwIfAborted();
	return page.items.find((item) =>
		sku ? item.sku === sku : !item.sku && normalizeSearch(item.name) === normalizeSearch(query)
	);
}

/** После конфликта меняются и ключ, и видимость. В обычном случае достаточно
 * одного чтения. Если прежний ключ исчез, найти исходный ID постранично.
 * Пустая правка вместо чтения заняла бы единственную очередь записи сервера. */
export async function reloadOffer(row: StockOffer, signal: AbortSignal) {
	const states = [row.hidden, !row.hidden];
	for (const hidden of states) {
		const found = await matchingOffer({ ...row, hidden }, signal);
		if (found?.id === row.id) return found;
	}
	for (const hidden of states) {
		let offset = 0;
		const limit = 500;
		while (true) {
			const page = await listStockOffers({ query: '', hidden, limit, offset }, signal);
			signal.throwIfAborted();
			const found = page.items.find((item) => item.id === row.id);
			if (found) return found;
			offset += page.items.length;
			if (!page.items.length || offset >= page.total) break;
		}
	}
	return null;
}
