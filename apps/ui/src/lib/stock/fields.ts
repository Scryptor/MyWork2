// The fields of a stock position: their labels and the words for the server's refusals. The add dialog
// and the panel both show them.
import type { DictionaryKind } from '$api/DictionaryKind';
import type { NewStockItem } from '$api/NewStockItem';
import { listDictionary } from '#lib/api/catalogs.js';
import { ApiError } from '#lib/api/client.js';
import { currencySymbol } from '#lib/format/currency.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import { categoryText } from './category-text.js';
import { balanceText } from './balance-text.js';

/** The keys of `NewStockItem` / `StockItemPatch` and what they are called on screen. */
export const STOCK_FIELDS = {
	name: 'Наименование',
	category_id: categoryText.field,
	part_type: 'Тип запчасти',
	device_type: 'Тип устройства',
	brand: 'Бренд',
	model: 'Модель',
	compatibility: ru.stock.compatibility.title,
	color: 'Цвет',
	note: 'Примечание',
	quantity: 'Количество',
	price: 'Цена',
	restock_threshold: 'Докупить при'
} as const;

export type StockField = keyof typeof STOCK_FIELDS;

/** Подсказка при пустом наименовании совпадает с mw_domain::stock::derived_name. */
export function generatedStockName(
	parts: Pick<NewStockItem, 'part_type' | 'device_type' | 'brand' | 'model' | 'color'>
): string {
	return [parts.part_type, parts.device_type, parts.brand, parts.model, parts.color]
		.map((part) => part.trim())
		.filter(Boolean)
		.join(' ');
}

/** Поля допускают ручной ввод и при недоступном справочнике. */
export async function loadStockDictionaries() {
	const values = (kind: DictionaryKind) =>
		listDictionary(kind)
			.then((list) => list.map((item) => item.value))
			.catch(() => []);
	const [part_type, device_type, brand, color] = await Promise.all([
		values('part_type'),
		values('device_type'),
		values('brand'),
		values('color')
	]);
	return { part_type, device_type, brand, color };
}

/** Photos of one position (`mw_domain::stock::MAX_STOCK_PHOTOS`). */
export const MAX_STOCK_PHOTOS = 3;

/** Limits of the server (`mw_domain::stock`): shown in the words of the refusals. */
export const MAX_STOCK_QUANTITY = 1_000_000;
export const MAX_STOCK_PRICE = 1_000_000_000;
export const MAX_TEXT_CHARS = 200;
export const MAX_NOTE_CHARS = 2000;

const label = (field: string): string =>
	Object.hasOwn(STOCK_FIELDS, field) ? STOCK_FIELDS[field as StockField] : field;

/** What a refusal of the server (`required`, `too_long`, `out_of_range`, `deleted`) says about a field. */
export function stockFieldMessage(field: string, code: string): string {
	const t = ru.stock.errors;
	if (field === 'compatibility') {
		const c = ru.stock.compatibility;
		if (code === 'required') return c.required;
		if (code === 'too_long') return c.tooLong;
		if (code === 'too_many') return c.tooMany;
	}
	if (field === 'category_id' && code === 'invalid') return categoryText.invalidCategory;
	if (field === 'quantity' && code === 'point_required') return balanceText.totalHint;
	if (field === 'service_point_id') return 'Выберите действующую точку';
	switch (code) {
		case 'required':
			return t.nameRequired;
		case 'too_long':
			return t.tooLong(label(field), field === 'note' ? MAX_NOTE_CHARS : MAX_TEXT_CHARS);
		case 'out_of_range':
			return field === 'price'
				? t.priceRange(label(field), currencySymbol())
				: t.quantityRange(label(field));
		case 'deleted':
			return t.deleted;
		case 'no_such_place':
			return ru.stock.places.noSuchPlace;
		default:
			return t.invalid(label(field));
	}
}

/** The messages of a validation error of the server by field; anything else has none. */
export function stockFieldErrors(e: unknown): Record<string, string> {
	if (!(e instanceof ApiError) || e.code !== 'validation') return {};
	return Object.fromEntries(
		(e.body?.fields ?? []).map((f) => [f.field, stockFieldMessage(f.field, f.code)])
	);
}
