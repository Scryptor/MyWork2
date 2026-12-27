// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { category, data } from './categories.test-helper.js';
import { categoryPath, categoryRows, categoryBranch, suggestCategory } from './categories.js';

it('предлагает готовый путь во множественном числе только при однозначном совпадении обоих уровней', () => {
	const tree = [...data.categories, category(8, null, 'Смартфоны'), category(9, 8, 'Дисплеи')];
	expect(suggestCategory(tree, 'Ноутбук', 'Матрица')).toBe(2);
	expect(suggestCategory(tree, ' ПЛАНШЕТ ', 'матрица')).toBe(6);
	expect(suggestCategory(tree, 'Смартфон', 'Дисплей')).toBe(9);
	expect(suggestCategory(tree, 'Ноутбук', 'Дисплей')).toBeNull();
	expect(suggestCategory(tree, 'Ноут', 'Матрица')).toBeNull();
	expect(suggestCategory([...tree, category(10, 1, 'Матрица')], 'Ноутбук', 'Матрица')).toBeNull();
});

describe('Пути и ветви категорий', () => {
	it('показывает полный путь двух одноимённых ветвей, отличает пропавшую категорию от пустой', () => {
		expect(categoryPath(data.categories, 4)).toBe('Ноутбуки › Матрицы › BOE');
		expect(categoryPath(data.categories, 6)).toBe('Планшеты › Матрицы');
		expect(categoryPath(data.categories, 0)).toBe('Без категории');
		expect(categoryPath(data.categories, null)).toBe('Без категории');
		expect(categoryPath(data.categories, 21)).toBe('Категория № 21');
	});
	it('раскрывает выбранный путь в алфавитном порядке независимо от порядка ответа', () => {
		const open = categoryBranch(data.categories, 4);
		expect(open).toEqual([1, 2, 4]);
		expect(
			categoryRows(data.categories, new Set(open), '').map((r) => [r.category.id, r.depth])
		).toEqual([
			[1, 0],
			[2, 1],
			[4, 2],
			[3, 1],
			[5, 0],
			[7, 0]
		]);
	});
	it('находит вложенные категории по словам пути и сохраняет их предков', () => {
		const filtered = (q: string) =>
			categoryRows(data.categories, new Set(), q).map((r) => r.category.id);
		expect(filtered('МАТР ноут')).toEqual([1, 2, 4]);
		expect(filtered('boe')).toEqual([1, 2, 4]);
		expect(filtered('разъем')).toEqual([7]);
		expect(filtered('Камеры')).toEqual([]);
	});
	it('не предлагает перенос в себя или потомков даже при поиске', () => {
		expect(
			categoryRows(data.categories, new Set([1, 2, 5]), '', 1).map((r) => r.category.id)
		).toEqual([5, 6, 7]);
		expect(categoryRows(data.categories, new Set(), 'boe', 1)).toEqual([]);
	});
	it('обходит глубокую ветку без рекурсии', () => {
		const deep = Array.from({ length: 12000 }, (_, i) => category(i + 1, i || null, 'Я'));
		const path = categoryBranch(deep, 12000);
		expect(path).toHaveLength(12000);
		expect(categoryRows(deep, new Set(path), '').at(-1)?.depth).toBe(11999);
	});
});
