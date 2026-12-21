// Снимок для mw-domain. Генерируется из установленной версии без сетевых запросов.
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

/** @typedef {[string, string, string[]?, string?, string?, string?]} NumberFormat */
/** @typedef {[string, unknown, string, number[], NumberFormat[]?, (string|0)?, (string|0)?, (string|0)?, (string|0)?]} Plan */
/** @type {{version: number, countries: Record<string, Plan>, country_calling_codes: Record<string, string[]>, nonGeographic: Record<string, Plan>}} */
const metadata = createRequire(import.meta.url)('libphonenumber-js/metadata.max.json');
if (metadata.version !== 4) throw new Error('Проверьте новую версию метаданных libphonenumber-js');
const target = fileURLToPath(
	new URL('../../../crates/mw-domain/src/phone/metadata.json', import.meta.url)
);
/** @type {Record<string, [string,number[],string]>} */
const regions = {};
/** @type {Record<string, [number[],string[][]]>} */
const codes = {};
for (const [region, [code, , , lengths, , trunk, , parsing, transform]] of Object.entries(
	metadata.countries
)) {
	// На незавершённом вводе ищем также без национального префикса.
	// Преобразования, затрагивающие сам номер, оставляем разбору полного телефона.
	regions[region] = [code, lengths, (parsing && !transform ? parsing : trunk) || ''];
}
for (const [code, countries] of Object.entries(metadata.country_calling_codes)) {
	const lengths = countries.flatMap((id) => regions[id]?.[1] ?? []);
	codes[code] = [
		[...new Set(lengths)].sort((a, b) => a - b),
		formats(metadata.countries[countries[0] ?? ''])
	];
}
for (const [code, entry] of Object.entries(metadata.nonGeographic)) {
	codes[code] = [entry[3], formats(entry)];
}

/** @param {Plan | undefined} entry */
function formats(entry) {
	if (!entry) throw new Error('В справочнике отсутствует план нумерации');
	return (entry[4] || []).map(([pattern, local, leading, , , international]) => [
		leading?.at(-1) ?? '',
		pattern,
		(international || local).replace(/[-.]+/g, ' ')
	]);
}

// По одной строке на код, чтобы при обновлении были видны изменившиеся правила.
/** @param {Record<string,unknown>} data */
const section = (data) =>
	Object.entries(data)
		.map(([id, value]) => JSON.stringify(id) + ':' + JSON.stringify(value))
		.join(',\n');
const output = '{"regions":{\n' + section(regions) + '\n},"codes":{\n' + section(codes) + '\n}}\n';
if (process.argv.includes('--check')) {
	if (readFileSync(target, 'utf8') !== output)
		throw new Error('Обновите справочник командой node scripts/phone-metadata.mjs');
} else {
	writeFileSync(target, output);
}
console.log('Телефонный справочник сверён, регионов — ' + Object.keys(regions).length);
