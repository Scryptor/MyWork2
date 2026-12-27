// @vitest-environment node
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

it('показывает дополнительный номер выбранной страны при одинаковом начале', () => {
	const c = client(2, {
		phones: [
			{ phone: '72900000000', country: 'RU', note: '' },
			{ phone: '375290000000', country: 'BY', note: '' }
		]
	});
	const national = clientSuggestion(c, 'phone', '290', 'BY');
	expect(national.primary.map((p) => p.text).join('')).toBe('+375 29 000 00 00');
	expect(national.primary.filter((p) => p.match).map((p) => p.text)).toEqual(['29 0']);
	const full = clientSuggestion(c, 'phone', '+37529');
	expect(full.primary.filter((p) => p.match).map((p) => p.text)).toEqual(['375 29']);
	const none = clientSuggestion(
		client(3, { phones: [{ phone: '0202555014', country: 'none', note: '' }] }),
		'phone',
		'02',
		'none'
	);
	expect(none.primary.map((p) => p.text).join('')).toBe('0202555014');
});

it('выделяет начало длинного телефона зоны +7 при вводе с кодом и без него', () => {
	const c = client(4, { phones: [{ phone: '790000000000001', country: 'RU', note: '' }] });
	for (const [q, country] of [
		['+7900', undefined],
		['900', 'RU']
	] as const) {
		const { primary } = clientSuggestion(c, 'phone', q, country);
		expect(
			primary
				.filter((p) => p.match)
				.map((p) => p.text)
				.join('')
				.replace(/\D/g, '')
		).toBe(q.replace('+', ''));
	}
});

it.each([
	['BY', '375290000000', '8029', '29'],
	['BY', '375290000000', '029', '29'],
	['GB', '442073334444', '0207', '207'],
	['IT', '3906123456', '06', '06']
])('выделяет национальное начало %s %s при наборе %s', (country, phone, query, part) => {
	const international = { phone, country, note: '' };
	const row = client(11, {
		phones: [{ phone: '12025550143', country: 'US', note: '' }, international]
	});
	const shown = clientSuggestion(row, 'phone', query, country);
	expect(
		shown.primary
			.filter((p) => p.match)
			.map((p) => p.text)
			.join('')
			.replace(/\D/g, '')
	).toBe(part);
});
