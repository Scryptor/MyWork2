import type { NewStockItem } from '$api/NewStockItem';
import type { StockOffer } from '$api/StockOffer';

const details = ['name', 'part_type', 'device_type', 'brand', 'model', 'color'] as const;
type Difference = (typeof details)[number] | 'price';

/** Выбор предложения не меняет цену, размещение и уже заполненные характеристики. */
export function offerDraft(current: NewStockItem, offer: StockOffer) {
	const draft = { ...current };
	const differences: Difference[] = [];
	for (const key of details) {
		if (!offer[key]) continue;
		const value = current[key].trim();
		if (!value) draft[key] = offer[key];
		else if (value !== offer[key]) differences.push(key);
	}
	if (offer.price !== null && offer.price !== current.price) differences.push('price');
	return { draft, differences };
}
