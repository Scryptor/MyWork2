// @vitest-environment node
import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import type { LabelForm } from '$api/LabelForm';
import { draft, examples, issueFor, fieldTypes } from './forms.js';

const catalog: LabelForm[] = JSON.parse(
	readFileSync('../../crates/mw-thermal/assets/forms.json', 'utf8')
);
it('форма показывает все виды полей. Подсказка простого текста не становится содержанием', () => {
	expect(catalog).toHaveLength(19);
	for (const form of catalog) {
		for (const field of form.fields) expect(fieldTypes).toContain(field.type);
	}
	const text = draft(catalog, 'text');
	expect(text.values).toMatchObject({ text: '', bold_first: true, align: 'left' });
	expect(issueFor(text)).toBeTruthy();
	expect(issueFor({ ...text, values: { ...text.values, text: 'Кабели' } })).toBe('');
});
it('образцы электроники открываются копиями, для новой нумерации в коде только номер', () => {
	const copy = draft(catalog, 'serial');
	expect(copy.values).toMatchObject({ code_source: 'number', digits: 4 });
	const list = examples(catalog);
	expect(list.map((e) => e.title)).toEqual([
		'Микросхема',
		'Резистор',
		'Конденсатор',
		'Разъём',
		'Плата',
		'Кабель'
	]);
	expect(list[4]?.spec?.values.icon).toBe('fx:pcb');
	expect(list[1]?.spec?.values.values).toBe('4k7');
	expect(draft(catalog, 'electronics').values.values).not.toBe('4k7');
});
