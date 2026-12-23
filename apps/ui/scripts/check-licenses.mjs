// Сверка перечня пакетов интерфейса без devDependencies.
import { execSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import { pathToFileURL } from 'node:url';
import { missingPackages } from './licenses.mjs';

// Минификатор Vite используется только при сборке.
function isBuildOnly(/** @type {string} */ packageName) {
	return packageName === 'lightningcss' || packageName.startsWith('lightningcss-');
}

function main() {
	const paths = execSync('npm ls --omit=dev --all --parseable', {
		encoding: 'utf8',
		maxBuffer: 64 * 1024 * 1024
	})
		.split('\n')
		.map((line) => line.trim())
		.filter(Boolean);
	const root = process.cwd();
	const lock = JSON.parse(readFileSync(join(root, 'package-lock.json'), 'utf8'));
	const seen = new Set();
	const required = new Set();
	for (const path of paths) {
		if (path === root || seen.has(path)) continue;
		// `$app` создаёт SvelteKit при синхронизации: это не пакет.
		if (!existsSync(join(path, 'package.json'))) continue;
		seen.add(path);
		const manifest = JSON.parse(readFileSync(join(path, 'package.json'), 'utf8'));
		if (isBuildOnly(manifest.name)) continue;
		const name = manifest.name + '@' + manifest.version;
		const key = relative(root, path).split(sep).join('/');
		// Дополнительные платформенные пакеты различаются на машинах сборки.
		if (!lock.packages[key]?.optional) required.add(name);
	}
	const list = readFileSync(join(root, 'static/licenses/NPM.txt'), 'utf8');
	for (const name of missingPackages(required, list)) console.warn('Нет в NPM.txt — ' + name);
	console.log(`Проверено пакетов интерфейса: ${required.size}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
