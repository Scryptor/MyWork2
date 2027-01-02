// @vitest-environment node
import { expect, it } from 'vitest';
import { fields } from './catalog.js';
import { exampleText } from './editor-example.js';
import type { MenuSection } from './types.js';

it('показывает вымышленное значение каждого поля, включая поля редких разделов', () => {
	for (const value of Object.keys(fields) as MenuSection[]) {
		for (const [id, label] of Object.entries(fields[value])) {
			const sample = exampleText(value, { kind: 'text', label, template: '{' + id + '}' });
			expect(sample, id).not.toMatch(/^$|^‹.+›$/);
			expect(sample, id).not.toBe(label);
		}
	}
});
