// @vitest-environment node
import { expect, it } from 'vitest';
import { stockItem } from '../places.test-helper.js';
import { copyStockDraft } from '../entry.js';
import { offer } from './offers.test-helper.js';
import { offerDraft } from './offer-draft.js';

it('Цена 238000 не заменяет 220000 без выбора', () => {
	const current = {
		...copyStockDraft(
			stockItem({ name: 'Моя деталь', price: 220000, brand: '', model: 'A52', category_id: 18 })
		),
		quantity: 3,
		service_point_id: 2,
		place: { rack_id: 4, shelf: 1, cell: 3 }
	};
	const result = offerDraft(current, offer());
	expect(result.draft).toEqual({ ...current, brand: 'Samsung', color: 'Белый' });
	expect(result.differences).toEqual(['name', 'model', 'price']);
	expect(current.brand).toBe('');
	expect(current.color).toBe('');
});

it('нулевая цена тоже требует выбора, а пустое поле из прайса не стирает значение', () => {
	const current = copyStockDraft(
		stockItem({ brand: 'Samsung', model: 'Galaxy A52', color: 'Чёрный' })
	);
	const result = offerDraft(current, offer({ price: 0, color: '' }));
	expect(result.draft.name).toBe('Модуль Galaxy A52 OLED');
	expect(result.draft.color).toBe('Чёрный');
	expect(result.draft.price).toBe(250000);
	expect(result.differences).toEqual(['price']);
	expect(offerDraft(current, offer({ price: null, color: '' })).differences).toEqual([]);
});
