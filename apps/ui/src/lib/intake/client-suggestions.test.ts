import { expect, it } from 'vitest';
import { client } from '#lib/app/fixtures.test-helper.js';
import { clientSuggestion } from './client-suggestions.js';

const example = (numbers: string[]) =>
	client(1, {
		full_name: 'Фёдоров Пётр',
		phones: numbers.map((phone) => ({ phone, note: '' }))
	});

it.each([
	[['123456', '81111000000'], '81', '+7 111 100-00-00', '1'],
	[['123456', '812345'], '81', '81-23-45', '81'],
	[['812345', '819012345678'], '+819', '819012345678', '819'],
	[['123456', '1234567890'], '+71', '+7 123 456-78-90', '1'],
	[['89001234567', '819012345678'], '+81', '819012345678', '81']
] as const)('показывает номер по настоящему префиксу %s %s', (phones, q, text, marked) => {
	const { primary } = clientSuggestion(example([...phones]), 'phone', q);
	expect(primary.map((p) => p.text).join('')).toBe(text);
	expect(primary.filter((p) => p.match).map((p) => p.text)).toEqual([marked]);
});

it('выделяет все фрагменты запроса внутри ФИО в любом порядке', () => {
	const { primary } = clientSuggestion(example([]), 'name', 'етр дор');
	expect(primary.filter((p) => p.match).map((p) => p.text)).toEqual(['дор', 'ётр']);
});
