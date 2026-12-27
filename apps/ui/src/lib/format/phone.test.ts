// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { dialNumber, formatPhone, phoneDigits, phoneKey } from './phone.js';

/** The same examples are in `crates/mw-domain/src/phone.rs` (`format_phone`): documents print numbers as here. */
const FORMAT_EXAMPLES: [string, string][] = [
	['89211234567', '+7 921 123-45-67'],
	['79211234567', '+7 921 123-45-67'],
	['9211234567', '+7 921 123-45-67'],
	['123456', '12-34-56'],
	['12345', '12345'],
	['19211234567', '19211234567'],
	['4951234567890', '4951234567890'],
	['', '']
];

describe('phone', () => {
	it.each([
		['12025550143', 'US', '+1 202 555-0143', '+12025550143'],
		['375290000000', 'BY', '+375 29 000 00 00', '+375290000000'],
		['77010000000', 'KZ', '+7 701 000-00-00', '+77010000000'],
		['390212345678', 'IT', '+39 02 1234 5678', '+390212345678'],
		['0123456789', 'none', '0123456789', '0123456789']
	])('показывает и набирает %s по правилам %s', (phone, country, shown, dial) => {
		expect(formatPhone(phone, country)).toBe(shown);
		expect(dialNumber(phone, country)).toBe(dial);
	});

	it('сравнивает все цифры с кодом, не теряя местные номера', () => {
		expect(phoneKey('12025550143', 'US')).not.toBe(phoneKey('72025550143', 'RU'));
		expect(phoneKey('12025550143', 'US')).not.toBe(phoneKey('12025550143'));
		expect(phoneKey('12025550143', 'US')).toBe(phoneKey('12025550143', 'intl'));
		expect(phoneKey('79000000000', 'RU')).toBe(phoneKey('89000000000'));
		expect(phoneKey('9000000000', 'none')).not.toBe(phoneKey('9000000000'));
		expect(phoneKey('812345', 'none')).toBe(phoneKey('812345'));
	});
	it.each(FORMAT_EXAMPLES)('formats «%s»', (digits, shown) => {
		expect(formatPhone(digits)).toBe(shown);
	});
	it('extracts digits', () => {
		expect(phoneDigits('+7 (921) 123-45-67')).toBe('79211234567');
	});
	it('one number written as +7, 8 or without the code has one key, as the server matches it', () => {
		expect(phoneKey('+7 (921) 123-45-67')).toBe('9211234567');
		expect(phoneKey('8 921 123 45 67')).toBe('9211234567');
		expect(phoneKey('9211234567')).toBe('9211234567');
		expect(phoneKey('2-12-34')).toBe('21234');
	});
	it('dials with the country code', () => {
		expect(dialNumber('79211234567')).toBe('+79211234567');
		expect(dialNumber('89211234567')).toBe('+79211234567');
		expect(dialNumber('9211234567')).toBe('+79211234567');
		expect(dialNumber('123456')).toBe('123456');
		expect(dialNumber('')).toBe('');
	});
});
