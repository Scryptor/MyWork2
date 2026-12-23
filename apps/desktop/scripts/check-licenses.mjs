// Сверка перечня обычных зависимостей настольной программы для всех целевых ОС.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { missingPackages } from '../../ui/scripts/licenses.mjs';

const TARGETS = [
	'x86_64-pc-windows-msvc',
	'aarch64-pc-windows-msvc',
	'aarch64-apple-darwin',
	'x86_64-apple-darwin',
	'x86_64-unknown-linux-gnu',
	'aarch64-unknown-linux-gnu'
];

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
			'{p}'
		],
		{ cwd: manifestDir, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }
	);
	return out
		.split('\n')
		.map(line => line.split(' (', 1)[0].trim().replace(' v', '@'))
		.filter(Boolean);
}

function main() {
	const manifestDir = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri');
	const seen = new Set(TARGETS.flatMap(target => packagesFor(target, manifestDir)));
	const list = readFileSync(new URL('../../ui/static/licenses/RUST.txt', import.meta.url), 'utf8');
	const thirdParty = [...seen].filter(pkg => !pkg.startsWith('mw-') && !pkg.startsWith('option-ext@'));
	for (const pkg of missingPackages(thirdParty, list)) console.warn('Нет в RUST.txt — ' + pkg);
	console.log(`Проверено сторонних пакетов настольной программы: ${thirdParty.length}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
