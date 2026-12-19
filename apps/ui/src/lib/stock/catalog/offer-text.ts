import type { StockOffer } from '$api/StockOffer';
import { formatMoney } from '#lib/format/money.js';
import { ru } from '#lib/i18n/ru.js';
import { STOCK_FIELDS } from '../fields.js';

const t = ru.stock.catalog;
export const offerFields = {
	name: STOCK_FIELDS.name,
	supplier: t.supplier,
	sku: t.sku,
	part_type: STOCK_FIELDS.part_type,
	device_type: STOCK_FIELDS.device_type,
	brand: STOCK_FIELDS.brand,
	model: STOCK_FIELDS.model,
	color: STOCK_FIELDS.color,
	category_path: 'Путь категории'
};
export const textFields = Object.keys(offerFields) as (keyof typeof offerFields)[];

export const supplierCode = (offer: StockOffer) =>
	[offer.supplier || t.noSupplier, offer.sku].filter(Boolean).join(' · ');
export const offerPrice = (price: StockOffer['price']) =>
	price === null ? '—' : formatMoney(price);

export function linkText(offer: StockOffer) {
	const link = offer.link;
	switch (link.kind) {
		case 'live':
			return t.openItem(link.id);
		case 'deleted':
			return t.deleted(link.id);
		case 'unavailable':
			return t.unavailable;
		case 'free':
			return t.choose;
	}
}
