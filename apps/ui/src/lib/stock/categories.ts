import type { StockCategory } from '$api/StockCategory';
import { normalizeSearch } from '#lib/format/search.js';
import { categoryText as t } from './category-text.js';

/** Идентификаторы от корня до самой категории. */
export function categoryBranch(categories: StockCategory[], id: number | null): number[] {
	const byId = new Map(categories.map((c) => [c.id, c]));
	const branch: number[] = [];
	while (id !== null && byId.has(id)) {
		const next = byId.get(id)!;
		byId.delete(id);
		branch.push(next.id);
		id = next.parent_id;
	}
	return branch.reverse();
}

export function categoryPath(categories: StockCategory[], id: number | null): string {
	if (!id) return t.none;
	const branch = categoryBranch(categories, id);
	if (!branch.length) return t.missing(id);
	const names = new Map(categories.map((c) => [c.id, c.name]));
	return branch.map((key) => names.get(key)).join(' › ');
}

// Подсказка для типичных пар «ноутбук / ноутбуки», «матрица / матрицы».
// Только для предварительного просмотра. Сами названия и поиск не меняются.
function possibleNames(text: string): string[] {
	const name = normalizeSearch(text);
	if (!/^[а-я]{3,}$/.test(name)) return [name];
	if (/[яьй]$/.test(name)) return [name, name.slice(0, -1) + 'и'];
	if (/[бвгджзклмнпрстфхцчшщ]а?$/.test(name)) {
		const stem = name.replace(/а$/, '');
		return [name, stem + (/[гкхжчшщ]$/.test(stem) ? 'и' : 'ы')];
	}
	return [name];
}

/** Нужен один полный путь из двух уровней. При неоднозначности решает пользователь. */
export function suggestCategory(
	categories: StockCategory[],
	device: string,
	part: string
): number | null {
	const devices = possibleNames(device);
	const parts = possibleNames(part);
	const roots = new Set(
		categories
			.filter((c) => c.parent_id === null && devices.includes(normalizeSearch(c.name)))
			.map((c) => c.id)
	);
	const matches = categories.filter(
		(c) => c.parent_id !== null && roots.has(c.parent_id) && parts.includes(normalizeSearch(c.name))
	);
	return matches.length === 1 ? matches[0]!.id : null;
}

export interface CategoryRow {
	category: StockCategory;
	depth: number;
	hasChildren: boolean;
	expanded: boolean;
}

/** Плоский обход без рекурсии. При поиске слова могут относиться к разным уровням пути.
 * В списке родителей переносимую ветку целиком пропускаем. */
export function categoryRows(
	categories: StockCategory[],
	expanded: ReadonlySet<number>,
	query: string,
	exclude?: number
): CategoryRow[] {
	const children = new Map<number | null, StockCategory[]>();
	for (const c of categories) {
		if (c.id === exclude) continue;
		const siblings = children.get(c.parent_id);
		if (siblings) siblings.push(c);
		else children.set(c.parent_id, [c]);
	}
	const words = normalizeSearch(query).split(' ').filter(Boolean);
	const stack: { category: StockCategory; depth: number; missing: string[] }[] = [];
	const append = (parent: number | null, depth: number, missing: string[]) => {
		const siblings = children.get(parent) ?? [];
		siblings.sort((a, b) => b.name.localeCompare(a.name, 'ru'));
		for (const category of siblings) stack.push({ category, depth, missing });
	};
	append(null, 0, words);
	const rows: CategoryRow[] = [];
	const visible = new Set<number>();
	while (stack.length) {
		const { category, depth, missing } = stack.pop()!;
		const hasChildren = children.has(category.id);
		const open = hasChildren && (words.length > 0 || expanded.has(category.id));
		rows.push({ category, depth, hasChildren, expanded: open });
		const name = normalizeSearch(category.name);
		const left = missing.filter((word) => !name.includes(word));
		if (words.length && !left.length) visible.add(category.id);
		if (open) append(category.id, depth + 1, left);
	}
	if (!words.length) return rows;
	// Родители в выдаче сохраняют контекст одноимённых ветвей.
	for (let i = rows.length - 1; i >= 0; i--) {
		const { category } = rows[i]!;
		if (visible.has(category.id) && category.parent_id !== null) visible.add(category.parent_id);
	}
	return rows.filter((r) => visible.has(r.category.id));
}
