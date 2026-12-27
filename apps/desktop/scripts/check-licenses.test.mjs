import assert from 'node:assert/strict';
import { it } from 'node:test';
import { missingPackages } from '../../ui/scripts/licenses.mjs';

it('перечень компонентов учитывает точные версии независимо от лицензии', () => {
	const packages = ['one@1.2.3', '@example/ui@1.2.3', 'two@2.0.0'];
	const list = '@example/ui@1.2.30 | MIT\none@1.2.30 | MIT\r\n  two@2.0.0 | MPL-2.0\n';
	assert.deepEqual(missingPackages(packages, list), packages);
	assert.deepEqual(missingPackages(packages, list + '@example/ui@1.2.3 | MIT\none@1.2.3 | MIT\ntwo@2.0.0 | MPL-2.0'), []);
});
