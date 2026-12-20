/** Mirror of mw_domain::search::normalize_search: NFC, lowercase, ё→е, collapse whitespace, trim. */
export function normalizeSearch(input: string): string {
	return input
		.normalize('NFC')
		.toLowerCase()
		.replaceAll('ё', 'е')
		.split(/\s+/)
		.filter((w) => w !== '')
		.join(' ');
}

/** Точное совпадение идёт первым, остальные подсказки сохраняют исходный порядок. */
export function exactFirst<T>(items: readonly T[], text: string, label: (item: T) => string): T[] {
	const result = [...items];
	const query = normalizeSearch(text);
	if (query) {
		const exact = result.findIndex((item) => normalizeSearch(label(item)) === query);
		if (exact > 0) result.unshift(...result.splice(exact, 1));
	}
	return result;
}

/** Every word of the query occurs in the normalized text. */
export function matchesQuery(text: string, query: string): boolean {
	const haystack = normalizeSearch(text);
	return normalizeSearch(query)
		.split(' ')
		.filter((w) => w !== '')
		.every((w) => haystack.includes(w));
}
