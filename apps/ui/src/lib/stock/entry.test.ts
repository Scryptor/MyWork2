// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { copyStockDraft, sameStockDescription } from './entry.js';
import { place, stockItem } from './places.test-helper.js';

describe('copyStockDraft', () => {
	it('переносит только описание и общий порог, оставляя составное имя пустым', () => {
		const item = stockItem({
			name: '',
			display_name: 'Дисплей Телефон Apple iPhone 12 Чёрный',
			color: 'Чёрный',
			category_id: 9,
			note: 'С рамкой',
			quantity: 7,
			restock_threshold: 2,
			places: [place('A-1', 3)],
			balances: [{ service_point_id: 8, quantity: 7, unplaced: 4, restock_threshold: 5 }],
			compatibility: [{ brand: 'Apple', model: 'iPhone 12 Pro' }]
		});
		const draft = copyStockDraft(item);
		expect(draft).toMatchObject({ name: '', quantity: 0, place: null, restock_threshold: 2 });
		expect(draft).toEqual({
			name: '',
			category_id: 9,
			part_type: 'Дисплей',
			device_type: 'Телефон',
			brand: 'Apple',
			model: 'iPhone 12',
			color: 'Чёрный',
			note: 'С рамкой',
			price: 250000,
			compatibility: [{ brand: 'Apple', model: 'iPhone 12 Pro' }],
			quantity: 0,
			place: null,
			restock_threshold: 2
		});
	});

	it('Копия не разделяет объекты совместимости', () => {
		const item = stockItem({ compatibility: [{ brand: 'Кит', model: 'А2' }] });
		const draft = copyStockDraft(item);
		draft.compatibility[0]!.model = 'А3';
		expect(item.compatibility).toEqual([{ brand: 'Кит', model: 'А2' }]);
	});

	it('в серии ручное имя и длинный текст сохраняются полностью, место и точка выбираются отдельно', () => {
		const name = 'Экран '.repeat(40);
		const note = 'С маркировкой '.repeat(200);
		const sample = copyStockDraft(stockItem({ name, note, restock_threshold: 0 }));
		const next = copyStockDraft({
			...sample,
			quantity: 9,
			service_point_id: 4,
			place: { rack_id: 3, shelf: 2, cell: 1 }
		});
		expect(next).toMatchObject({ name, note, quantity: 0, place: null, restock_threshold: 0 });
		expect(next).not.toHaveProperty('service_point_id');
	});
});

it('сравнение с образцом игнорирует края текста, количество, точку и ячейку, учитывает каждое поле описания', () => {
	const sample = copyStockDraft(
		stockItem({
			name: 'Модуль',
			color: 'Белый',
			note: 'С рамкой',
			compatibility: [{ brand: 'Лира', model: 'M1' }]
		})
	);
	const draft = {
		...sample,
		name: ' Модуль ',
		color: '  Белый',
		note: 'С рамкой\n',
		quantity: 7,
		service_point_id: 2,
		place: { rack_id: 1, shelf: 1, cell: 1 },
		compatibility: [{ brand: ' Лира', model: ' M1 ' }]
	};
	expect(sameStockDescription(draft, sample)).toBe(true);
	for (const edit of [
		{ name: '' },
		{ category_id: 1 },
		{ part_type: '' },
		{ device_type: '' },
		{ brand: '' },
		{ model: 'M2' },
		{ color: 'Синий' },
		{ note: '' },
		{ compatibility: [] },
		{ price: 0 },
		{ restock_threshold: 0 }
	])
		expect(sameStockDescription({ ...draft, ...edit }, sample)).toBe(false);
});
