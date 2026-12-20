import { normalizeSearch } from '#lib/format/index.js';

/** В старых справочниках название одной работы может занимать несколько строк акта. */
export function splitWorks(value: string, items: readonly string[]): string[] {
	const lines = value.split(/\r\n?|\n/);
	const legacy = items
		.filter((item) => /[\r\n]/.test(item.trim()))
		.map((item) => item.split(/\r\n?|\n/).map(normalizeSearch))
		.sort((a, b) => b.length - a.length);
	if (!legacy.length) return lines;
	const keys = lines.map(normalizeSearch);
	const groups: string[] = [];
	for (let i = 0; i < lines.length;) {
		const match = legacy.find((parts) => parts.every((part, j) => keys[i + j] === part));
		const size = match?.length ?? 1;
		groups.push(lines.slice(i, i + size).join('\n'));
		i += size;
	}
	return groups;
}
