import { expect, it } from 'vitest';
import { missingPackages } from './licenses.mjs';

it('перечень компонентов включает точные версии пакетов интерфейса', () => {
	const packages = ['@example/ui@1.2.3', 'two@2.0.0'];
	const list = '@example/ui@1.2.30 | MIT\r\n  two@2.0.0 | MPL-2.0\n';
	expect(missingPackages(packages, list)).toEqual(packages);
	expect(missingPackages(packages, list + '@example/ui@1.2.3 | MIT\ntwo@2.0.0 | MPL-2.0')).toEqual(
		[]
	);
});
