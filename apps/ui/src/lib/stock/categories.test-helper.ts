import type { StockCategories } from '$api/StockCategories';
import type { StockCategory } from '$api/StockCategory';

export function category(
	id: number,
	parent_id: number | null,
	name: string,
	positions = 0
): StockCategory {
	return { id, parent_id, name, positions, version: 3 };
}

export const data: StockCategories = {
	total: 7,
	uncategorized: 1,
	categories: [
		category(4, 2, 'BOE', 2),
		category(2, 1, 'Матрицы', 2),
		category(6, 5, 'Матрицы', 1),
		category(5, null, 'Планшеты', 1),
		category(3, 1, 'Шлейфы', 3),
		category(1, null, 'Ноутбуки', 5),
		category(7, null, 'Разъёмы')
	]
};
