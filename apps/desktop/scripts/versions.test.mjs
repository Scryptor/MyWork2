import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { versionProblems } from './versions.mjs';

const root = fileURLToPath(new URL('../../../', import.meta.url));

test('версии MyWork совпадают во всех файлах', () => {
	assert.deepEqual(versionProblems(root), []);
});

test('инструкция сервера не привязана к номеру выпуска', () => {
	const guide = readFileSync(join(root, 'docs/server-deploy.md'), 'utf8');
	const section = guide.match(/^## Готовые архивы[\s\S]*?(?=^## )/m)?.[0];
	assert.ok(section, 'Нет раздела «Готовые архивы»');
	assert.doesNotMatch(section, /v\d|MyWork-Server_\d|mywork-server:\d|^## Готовые архивы \d/m);
	assert.ok(section.includes('https://github.com/Scryptor/MyWork2/releases/latest'));
	assert.ok(section.includes('13-MyWork-Server_${version}_docker_amd64.tar.gz'));
	assert.ok(section.includes('mywork-server:$version'));
});

test('находит отставшую версию', t => {
	const copy = mkdtempSync(join(tmpdir(), 'mywork-versions-'));
	t.after(() => rmSync(copy, { recursive: true, force: true }));
	const version = JSON.parse(readFileSync(join(root, 'apps/ui/package.json'))).version;
	const files = ['Cargo.toml', 'Cargo.lock', 'apps/desktop/src-tauri/Cargo.toml',
		'apps/pc-diagnostics/Cargo.toml', 'apps/pc-diagnostics/Cargo.lock',
		'apps/desktop/src-tauri/Cargo.lock', 'apps/desktop/src-tauri/tauri.conf.json',
		'docs/releases/' + version + '.md',
		...['ui', 'desktop'].flatMap(app => ['package.json', 'package-lock.json'].map(name => 'apps/' + app + '/' + name)),
		...['README', 'RUST', 'NPM', 'NOTICES'].map(name => 'apps/ui/static/licenses/' + name + '.txt')];
	for (const file of files) {
		mkdirSync(dirname(join(copy, file)), { recursive: true });
		writeFileSync(join(copy, file), readFileSync(join(root, file)));
	}
	assert.deepEqual(versionProblems(copy), []);
	for (const file of files.slice(1)) {
		const path = join(copy, file);
		const original = readFileSync(path, 'utf8');
		if (file === 'apps/pc-diagnostics/Cargo.toml') {
			writeFileSync(path, original.replace(/^version = ".+"$/m, 'version = "0.0.0"'));
			assert.equal(versionProblems(copy).filter(text => text.includes('mw-pc-diagnostics')).length, 3);
			writeFileSync(path, original);
			continue;
		}
		if (file.endsWith('.md')) rmSync(path);
		else if (file.endsWith('Cargo.lock')) {
			writeFileSync(path, original.replace(/(name = "mw-pc-diagnostics"\r?\nversion = ")[^"]+/, (_, prefix) => prefix + '0.0.0'));
			const mismatch = versionProblems(copy);
			assert.equal(mismatch.length, 1, file);
			assert.ok(mismatch[0].includes(file + ' (mw-pc-diagnostics)'), mismatch[0]);
			writeFileSync(path, original.replace('name = "mw-pc-diagnostics"', 'name = "test-other"'));
			assert.equal(versionProblems(copy).length, 1, file);
			writeFileSync(path, original);
			if (file === 'apps/pc-diagnostics/Cargo.lock') continue;
			writeFileSync(path, original.replace(/(name = "mw-core"\r?\nversion = ")[^"]+/, (_, prefix) => prefix + '0.0.0'));
		} else if (file.endsWith('package-lock.json')) {
			const lock = JSON.parse(original);
			lock.packages[''].version = '0.0.0';
			writeFileSync(path, JSON.stringify(lock));
			assert.equal(versionProblems(copy).length, 1, file);
			lock.packages[''].version = version;
			lock.version = '0.0.0';
			writeFileSync(path, JSON.stringify(lock));
		} else writeFileSync(path, original.replace(version, '0.0.0'));
		const problems = versionProblems(copy);
		assert.equal(problems.length, 1, file);
		assert.ok(problems[0].includes(file), problems[0]);
		writeFileSync(path, original);
	}
});
