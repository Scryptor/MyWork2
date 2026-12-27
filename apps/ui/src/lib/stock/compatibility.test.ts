// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { searchDevice } from './compatibility.js';
import { stockItem } from './places.test-helper.js';

describe('Подпись позиции при поиске по словам', () => {
	const part = stockItem({
		display_name: 'Код поставщика',
		brand: 'Samsung',
		model: 'A515',
		compatibility: [
			{ brand: 'Samsung', model: 'A505' },
			{ brand: 'Honor', model: 'X9' }
		]
	});

	it('показывает основную модель вместо другой того же бренда', () => {
		expect(searchDevice(part, 'Samsung A515')).toBe('Samsung A515');
		expect(searchDevice(part, 'Samsung A505')).toBe('Samsung A505');
	});

	it('предпочитает полное обозначение модели при одинаковом числе совпавших слов', () => {
		const similar = {
			...part,
			model: 'A515 Plus',
			compatibility: [{ brand: 'Samsung', model: 'A515' }]
		};
		expect(searchDevice(similar, 'A515')).toBe('Samsung A515');
		expect(searchDevice({ ...similar, display_name: 'Экран Samsung A515 Plus' }, 'A515')).toBe(
			'Samsung A515'
		);
		expect(searchDevice(similar, 'Samsung A515 Plus')).toBe('Samsung A515 Plus');
		expect(
			searchDevice(
				{
					...part,
					compatibility: [
						{ brand: 'Лира', model: 'Z5 Plus' },
						{ brand: 'Лира', model: 'Z5' }
					]
				},
				'разъём  z5'
			)
		).toBe('Лира Z5');
	});

	it('не дописывает основную модель по фрагменту, который уже виден в новом названии', () => {
		const renamed = stockItem({
			display_name: 'Обновлено-123 changed-456',
			brand: '',
			model: 'M-changed-456',
			compatibility: []
		});
		expect(searchDevice(renamed, 'changed-456')).toBe('');
		expect(searchDevice(renamed, 'Обновлено CHANGED-456')).toBe('');
		expect(searchDevice(renamed, 'M-changed')).toBe('M-changed-456');
		expect(searchDevice(renamed, 'обновлено M-changed-456')).toBe('M-changed-456');
	});

	it('не повторяет видимое в названии и не добавляет подпись без совпадения устройства', () => {
		expect(searchDevice({ ...part, display_name: 'Экран HONOR x9' }, 'Honor X9')).toBe('');
		expect(searchDevice({ ...part, display_name: 'Экран Samsung A515' }, 'a515')).toBe('');
		expect(searchDevice(part, 'код')).toBe('');
		expect(searchDevice(part, '')).toBe('');
	});
});
