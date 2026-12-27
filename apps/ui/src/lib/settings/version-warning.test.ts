// @vitest-environment node
import { expect, it } from 'vitest';
import { outdatedSide } from './version-warning.js';

it.each([
	['0.1.7', '0.1.8'],
	['0.1.9', '0.1.10'],
	['0.0.8.6', '0.1.0'],
	['0.0.8', '0.0.8.6'],
	['0.1.8-rc.2', '0.1.8-rc.10'],
	['0.1.8-rc.10', '0.1.8'],
	['0.1.8-beta', '0.1.8-beta.1'],
	['0.1.8-1', '0.1.8-beta'],
	['0.1.8-beta.2', '0.1.8-rc.1']
])('определяет, где обновить MyWork при версиях %s и %s', (older, newer) => {
	expect(outdatedSide(older, newer)).toBe('client');
	expect(outdatedSide(newer, older)).toBe('server');
});

it('пропускает совпадающие версии и неизвестный формат', () => {
	for (const version of ['0.1.8', '0.1.8-rc.2', '0.0.8.6']) {
		expect(outdatedSide(version, version)).toBeNull();
	}
	for (const version of ['', 'dev', '0.2', '0.1.9-', '0.2.0-beta..1', '0.1.9-01', '0.1.08']) {
		expect(outdatedSide(version, '0.1.8')).toBeNull();
		expect(outdatedSide('0.1.8', version)).toBeNull();
	}
});
