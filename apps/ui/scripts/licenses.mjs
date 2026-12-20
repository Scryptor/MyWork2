export const ALLOWED_LICENSES = new Set([
	'MIT',
	'MIT-0',
	'Apache-2.0',
	'Apache-2.0 WITH LLVM-exception',
	'BSD-2-Clause',
	'BSD-3-Clause',
	'ISC',
	'0BSD',
	'Zlib',
	'Unicode-3.0',
	'Unicode-DFS-2016'
]);

/**
 * Сверяем только начало строки. Название пакета может содержать префикс области, например @scope/.
 * @param {Iterable<string>} packages Имена вместе с версиями.
 * @param {string} listText Содержимое RUST.txt или NPM.txt.
 */
export function missingPackages(packages, listText) {
	const listed = new Set(listText.split(/\r?\n/).map((line) => line.split(/\s/, 1)[0]));
	return [...new Set(packages)].filter((name) => !listed.has(name));
}
