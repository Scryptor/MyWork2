// Разбор SPDX-выражений проверки лицензий: `npm test` (его же запускает `npm run licenses`).
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { readFileSync } from 'node:fs';
import { isAllowed } from './check-licenses.mjs';

it('deny.toml разрешает те же лицензии, что и проверки npm', async () => {
	const deny = readFileSync(new URL('../../../deny.toml', import.meta.url), 'utf8');
	const list = deny.match(/^allow\s*=\s*\[([^\]]+)\]/m)[1].replace(/#.*/g, '');
	const licenses = new Set([...list.matchAll(/"([^"]+)"/g)].map(match => match[1]));
	assert.ok(licenses.has('MIT-0') && licenses.has('Unicode-DFS-2016'));
	const { ALLOWED_LICENSES } = await import('../../ui/scripts/licenses.mjs');
	assert.deepEqual(licenses, ALLOWED_LICENSES);
});

it('перечень компонентов совпадает с зависимостями', async () => {
	const { missingPackages } = await import('../../ui/scripts/licenses.mjs');
	const packages = ['one@1.2.3', 'two@2.0.0'];
	const list = 'one@1.2.30 | MIT\r\n  two@2.0.0 | Apache-2.0\n';
	assert.deepEqual(missingPackages(packages, list), packages);
	assert.deepEqual(missingPackages(packages, list + 'one@1.2.3 | MIT\ntwo@2.0.0 | Apache-2.0'), []);
});

describe('isAllowed', () => {
	it('пропускает разрешённые лицензии и двойные лицензии', () => {
		assert.equal(isAllowed('MIT'), true);
		assert.equal(isAllowed('MIT OR Apache-2.0'), true);
		assert.equal(isAllowed('MIT/Apache-2.0'), true);
		assert.equal(isAllowed('Apache-2.0 WITH LLVM-exception'), true);
		assert.equal(isAllowed('(MIT OR Apache-2.0) AND Unicode-3.0'), true);
	});

	it('AND связывает сильнее OR, скобки соблюдаются', () => {
		assert.equal(isAllowed('GPL-3.0 AND (MIT OR Apache-2.0)'), false);
		assert.equal(isAllowed('(MIT OR GPL-3.0) AND Apache-2.0'), true);
		assert.equal(isAllowed('MIT OR GPL-3.0 AND Apache-2.0'), true);
		assert.equal(isAllowed('MIT AND GPL-3.0 OR MPL-2.0'), false);
	});

	it('исключение WITH — часть лицензии', () => {
		assert.equal(isAllowed('GPL-2.0 WITH Classpath-exception-2.0'), false);
		assert.equal(isAllowed('MIT WITH LLVM-exception'), false);
	});

	it('отказывает копилефту, пустому и неразборчивому выражению', () => {
		assert.equal(isAllowed('MPL-2.0'), false);
		assert.equal(isAllowed(''), false);
		assert.equal(isAllowed(undefined), false);
		assert.equal(isAllowed('(MIT OR Apache-2.0'), false);
		assert.equal(isAllowed('MIT OR'), false);
		assert.equal(isAllowed('MIT Apache-2.0'), false);
		assert.equal(isAllowed('MIT WITH'), false);
	});
});
