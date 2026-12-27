// @vitest-environment node
import { expect, it } from 'vitest';
import { countryOptions, phoneCountries } from './phone-countries.js';

it('предлагает все страны с названиями и запоминает регион при общем коде', () => {
	expect(phoneCountries.length).toBe(245);
	expect(phoneCountries.every((item) => item.name && item.code && item.name !== item.id)).toBe(
		true
	);
	const matches = (text: string) => countryOptions(text, 'RU').map((item) => item.id);
	expect(matches('').slice(0, 2)).toEqual(['RU', 'none']);
	expect(matches('Беларусь')).toEqual(['BY']);
	expect(matches('375')).toEqual(['BY']);
	expect(matches(' +7 ')).toEqual(['RU', 'KZ']);
	expect(matches('США')).toContain('US');
	expect(matches('Соединённые Штаты')).toContain('US');
	expect(matches('без префикса')).toEqual(['none']);
	expect(matches('+1')).toEqual(expect.arrayContaining(['US', 'CA']));
});
