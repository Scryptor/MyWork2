// Проверка лицензий дерева dependencies (без devDependencies).
import { execSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import { pathToFileURL } from 'node:url';
import { ALLOWED_LICENSES, missingPackages } from './licenses.mjs';
import { spdxAllowed } from './spdx.mjs';

// В package.json нет поля license, но в пакете лежит файл LICENSE с текстом MIT.
const LICENSE_OVERRIDES = new Map([['svelte-toolbelt', 'MIT']]);

// Инструмент сборки Vite (минификатор CSS, MPL-2.0): попадает в дерево как зависимость vite,
// но в собранный интерфейс не входит и не распространяется.
function isBuildOnly(/** @type {string} */ packageName) {
	return packageName === 'lightningcss' || packageName.startsWith('lightningcss-');
}

/** @param {string} packageName */
function isFontPackage(packageName) {
	return packageName.startsWith('@fontsource/') || packageName.startsWith('@fontsource-variable/');
}

/**
 * SPDX-выражение (`spdx.mjs`): `AND` сильнее `OR`, скобки соблюдаются; OFL-1.1 — только у шрифтов.
 * @param {string} license
 * @param {string} packageName
 * @returns {boolean}
 */
export function isAllowed(license, packageName) {
	return spdxAllowed(license, (id) =>
		id === 'OFL-1.1' ? isFontPackage(packageName) : ALLOWED_LICENSES.has(id)
	);
}

/** @param {{ license?: string | { type?: string }, licenses?: Array<string | { type?: string }> }} manifest */
function licenseOf(manifest) {
	if (typeof manifest.license === 'string') return manifest.license;
	if (typeof manifest.license === 'object' && typeof manifest.license.type === 'string')
		return manifest.license.type;
	if (Array.isArray(manifest.licenses)) {
		return manifest.licenses.map((l) => (typeof l === 'string' ? l : (l.type ?? ''))).join(' OR ');
	}
	return '';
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
	const violations = [];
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
		const license = licenseOf(manifest) || LICENSE_OVERRIDES.get(manifest.name) || '';
		if (!isAllowed(license, manifest.name)) {
			violations.push(`${manifest.name}@${manifest.version}: ${license || 'нет лицензии'}`);
		}
	}
	const list = readFileSync(join(root, 'static/licenses/NPM.txt'), 'utf8');
	for (const name of missingPackages(required, list)) violations.push('Нет в NPM.txt — ' + name);
	if (violations.length > 0) {
		console.error(violations.join('\n'));
		process.exit(1);
	}
	console.log(`Лицензии в порядке: ${seen.size} пакетов`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
