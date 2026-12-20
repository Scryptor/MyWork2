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

test('находит отставшую версию', t => {
	const copy = mkdtempSync(join(tmpdir(), 'mywork-versions-'));
	t.after(() => rmSync(copy, { recursive: true, force: true }));
	const version = JSON.parse(readFileSync(join(root, 'apps/ui/package.json'))).version;
	const files = ['Cargo.toml', 'Cargo.lock', 'apps/desktop/src-tauri/Cargo.toml',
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
		if (file.endsWith('.md')) rmSync(path);
		else if (file.endsWith('Cargo.lock')) {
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
