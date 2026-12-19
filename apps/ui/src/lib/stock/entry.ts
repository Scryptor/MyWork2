import type { NewStockItem } from '$api/NewStockItem';
import type { StockItem } from '$api/StockItem';
import { sameValue } from '#lib/orders/merge.js';
import { additionalDevices } from './compatibility.js';
import { MAX_NOTE_CHARS, MAX_TEXT_CHARS, stockFieldMessage } from './fields.js';

/** У новой позиции своё размещение, остаток и история. Точку предлагает форма добавления. */
export function copyStockDraft(item: StockItem | NewStockItem): NewStockItem {
	return {
		name: item.name,
		category_id: item.category_id,
		part_type: item.part_type,
		device_type: item.device_type,
		brand: item.brand,
		model: item.model,
		color: item.color,
		compatibility: item.compatibility.map(({ brand, model }) => ({ brand, model })),
		note: item.note,
		price: item.price,
		restock_threshold: item.restock_threshold,
		quantity: 0,
		place: null
	};
}

const textFields = ['name', 'part_type', 'device_type', 'brand', 'model', 'color', 'note'] as const;

/** Импортированные значения могут превышать текущий предел. Считаем символы, как на сервере. */
export function stockEntryErrors(form: NewStockItem): Record<string, string> {
	const errors: Record<string, string> = {};
	for (const field of textFields) {
		const limit = field === 'note' ? MAX_NOTE_CHARS : MAX_TEXT_CHARS;
		if (Array.from(form[field].trim()).length > limit)
			errors[field] = stockFieldMessage(field, 'too_long');
	}
	return errors;
}

/** Одно и то же описание для проверки совпадения и записи нового артикула. */
export function stockDescription(form: NewStockItem): NewStockItem {
	const item = copyStockDraft(form);
	for (const field of textFields) item[field] = item[field].trim();
	item.compatibility = additionalDevices(
		item,
		item.compatibility.map(({ brand, model }) => ({
			brand: brand.trim(),
			model: model.trim()
		}))
	);
	return item;
}

export function sameStockDescription(a: NewStockItem, b: NewStockItem): boolean {
	return sameValue(stockDescription(a), stockDescription(b));
}
