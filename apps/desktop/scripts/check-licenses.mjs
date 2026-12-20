// Лицензии того, что входит в программу для компьютера: обычные зависимости workspace `src-tauri` (без
// зависимостей сборки и процедурных макросов) на всех трёх ОС. Разрешены лицензии из AGENTS.md; SPDX-выражение
// разбирает общий с интерфейсом `apps/ui/scripts/spdx.mjs` (`AND` сильнее `OR`, скобки, `WITH`), так двойные
// лицензии с MIT или Apache проходят, а `GPL-3.0 AND (MIT OR Apache-2.0)` — нет.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { ALLOWED_LICENSES, missingPackages } from '../../ui/scripts/licenses.mjs';
import { spdxAllowed } from '../../ui/scripts/spdx.mjs';

const TARGETS = [
	'x86_64-pc-windows-msvc',
	'aarch64-pc-windows-msvc',
	'aarch64-apple-darwin',
	'x86_64-apple-darwin',
	'x86_64-unknown-linux-gnu',
	'aarch64-unknown-linux-gnu'
];

/**
 * @param {string | undefined} license SPDX-выражение (`/` старых манифестов — то же, что `OR`)
 * @returns {boolean}
 */
export function isAllowed(license) {
	return spdxAllowed(license, (id) => ALLOWED_LICENSES.has(id));
}

/** Строки `имя версия|лицензия` обычных зависимостей для одной цели. */
function packagesFor(target, manifestDir) {
	const out = execFileSync(
		'cargo',
		[
			'tree',
			'--locked',
			'--target',
			target,
			'-e',
			'normal,no-proc-macro',
			'--prefix',
			'none',
			'--format',
			'{p}|{l}'
		],
		{ cwd: manifestDir, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }
	);
	return out
		.split('\n')
		.map((line) => line.replace(/ \(\*\)$/, '').trim())
		.filter(Boolean);
}

function main() {
	const manifestDir = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri');
	/** @type {Map<string, Set<string>>} пакет → цели, где он есть */
	const bad = new Map();
	const seen = new Set();
	for (const target of TARGETS) {
		for (const line of packagesFor(target, manifestDir)) {
			const cut = line.lastIndexOf('|');
			const pkg = line.slice(0, cut).replace(/ \(.*\)$/, '');
			const license = line.slice(cut + 1);
			seen.add(pkg.replace(' v', '@'));
			if (!isAllowed(license)) {
				const key = `${pkg}: ${license || 'нет лицензии'}`;
				if (!bad.has(key)) bad.set(key, new Set());
				bad.get(key).add(target);
			}
		}
	}
	const list = readFileSync(new URL('../../ui/static/licenses/RUST.txt', import.meta.url), 'utf8');
	const thirdParty = [...seen].filter(pkg => !pkg.startsWith('mw-') && !pkg.startsWith('option-ext@'));
	const missing = missingPackages(thirdParty, list);
	if (bad.size > 0 || missing.length > 0) {
		for (const pkg of missing) console.error('Нет в RUST.txt — ' + pkg);
		for (const [key, targets] of bad) console.error(`${key} (${[...targets].join(', ')})`);
		process.exit(1);
	}
	console.log(`Лицензии программы для компьютера в порядке: ${seen.size} пакетов`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
