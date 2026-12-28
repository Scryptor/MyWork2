// @vitest-environment node
import { expect, it } from 'vitest';
import { compareDevice, imeiDigits, wrongCheckDigit } from './imei.js';

it('проверяет цифры только для IMEI и пустого выбора, даже если S/N похож на IMEI', () => {
	const numeric = '011245000000007';
	expect(imeiDigits(numeric, 'sn')).toBe('');
	expect(imeiDigits(numeric, 'imei')).toBe(numeric);
	expect(imeiDigits(numeric, null)).toBe(numeric);
});

it('разбирает один номер без потери нулей и не принимает составной серийный номер', () => {
	expect(imeiDigits(' 01 1245-00 ')).toBe('01124500');
	expect(imeiDigits('3500 4084-')).toBe('35004084');
	expect(imeiDigits('3500 4084 - ')).toBe('35004084');
	expect(imeiDigits('3500\u00a04084 000000-6')).toBe('350040840000006');
	for (const input of [
		'',
		'1234567',
		'1234567890123456',
		'SN-35004084',
		'35004084/T',
		'35004084 35004084',
		'35004084/12345',
		'1234--5678',
		'1234- -5678',
		'350040840000006-',
		'-35004084',
		'１２３４５６７８',
		'1\n2345678'
	])
		expect(imeiDigits(input)).toBe('');
});

it('проверяет контрольную цифру только у полного IMEI', () => {
	expect(wrongCheckDigit('35004084')).toBe(false);
	expect(wrongCheckDigit('35004084000000')).toBe(false);
	expect(wrongCheckDigit('350040840000006')).toBe(false);
	expect(wrongCheckDigit('350040840000007')).toBe(true);
});

const expected = { brand: 'Apple', model: 'iPhone 15' };

it('галочка требует совпадения обоих полей, учитывает повторение марки и игнорирует регистр и пробелы', () => {
	expect(compareDevice(' apple ', 'iPhone   15', expected)).toBe('match');
	expect(compareDevice('APPLE', 'Apple iPhone 15', expected)).toBe('match');
	expect(compareDevice('', 'iPhone 15', expected)).toBe('offer');
	expect(compareDevice('Apple', '', expected)).toBe('offer');
	expect(compareDevice('Apple', '  ', expected)).toBe('offer');
	expect(compareDevice('Google', '', expected)).toBe('mismatch');
	expect(compareDevice('', 'iPhone 15 Pro', expected)).toBe('mismatch');
	for (const model of [
		'iPhone 15+',
		'iPhone 15 Pro',
		'iPhone 15 5G',
		'iPhone 15 Ultra',
		'iPhone 1'
	]) {
		expect(compareDevice('Apple', model, expected)).toBe('mismatch');
	}
	expect(compareDevice('Apple', 'iPhone15', expected)).toBe('match');
});
