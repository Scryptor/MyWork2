// @vitest-environment node
import { describe, expect, it } from 'vitest';
import examples from 'libphonenumber-js/examples.mobile.json';
import { phoneCountries } from '#lib/settings/phone-countries.js';
import { formatPhone, phoneDigits } from './phone.js';
import { analysePhone } from './phone-entry.js';

describe('распознавание номера', () => {
	it.each([
		['RU', '9000000000', '79000000000', 'RU'],
		['RU', '89000000000', '79000000000', 'RU'],
		['RU', '79000000000', '79000000000', 'RU'],
		['RU', '8123456789', '78123456789', 'RU'],
		['RU', '812345', '812345', 'none'],
		['RU', '+7 701 123 45 67', '77011234567', 'KZ'],
		['RU', '8 701 123 45 67', '77011234567', 'KZ'],
		['RU', '+7 100 123-45-67', '71001234567', 'intl'],
		['RU', '+1 202 555 0143', '12025550143', 'US'],
		['RU', '+1 416 555 0143', '14165550143', 'CA'],
		['RU', '+1 999 555 0143', '19995550143', 'intl'],
		['BY', '29 000 00 00', '375290000000', 'BY'],
		['BY', '8 (029) 000-00-00', '375290000000', 'BY'],
		['RU', '+375 29 000 00 00', '375290000000', 'BY'],
		['IT', '06 123456', '3906123456', 'IT'],
		['GB', '020 7333 4444', '442073334444', 'GB'],
		['none', '0202555014', '0202555014', 'none'],
		['none', '+1 202 555-0143', '12025550143', 'US'],
		['RU', '+80012345678', '80012345678', 'intl']
	])('%s %s → %s %s', (selected, text, phone, country) => {
		const result = analysePhone({ selected, text });
		expect(result.error).toBeUndefined();
		expect(result).toMatchObject({ phone, country });
	});

	it.each([
		'8900',
		'81234567',
		'900000000',
		'+',
		'+1',
		'+1 123456',
		'+999 111111',
		'+120255501433',
		'123456 доб. 3',
		'12345 +7 900 000-00-00'
	])('не превращает обрывок %s в сохранённый номер', (text) => {
		expect(analysePhone({ selected: 'RU', text }).error).toBeTruthy();
	});

	it('не переопределяет явно выбранную страну с общим кодом', () => {
		expect(analysePhone({ selected: 'KZ', manual: true, text: '+7 900 123-45-67' }).country).toBe(
			'KZ'
		);
		expect(analysePhone({ selected: 'RU', manual: true, text: '+1 202 555-0143' }).country).toBe(
			'US'
		);
	});
});

it('сохраняет все цифры справочных примеров стран и территорий с кодом и без него', () => {
	const failures: string[] = [];
	for (const { id, code } of phoneCountries) {
		const national = examples[id];
		const digits = code + national;
		for (const text of [national, '+' + digits, formatPhone(digits, id)]) {
			const result = analysePhone({ selected: id, text, manual: true });
			if (
				!national ||
				result.error ||
				result.phone !== digits ||
				result.country !== id ||
				phoneDigits(formatPhone(result.phone, result.country)) !== digits
			)
				failures.push(
					id +
						' ' +
						(text.startsWith('+') ? 'с кодом' : 'без кода') +
						' ' +
						(result.error ?? 'цифры')
				);
		}
	}
	expect(failures).toEqual([]);
});

it('код из одной страны распознаётся сразу, общий код не назначает страну без номера', () => {
	expect(analysePhone({ selected: 'RU', text: '+375' }).country).toBe('BY');
	expect(analysePhone({ selected: 'RU', text: '+1' }).country).toBe('intl');
	expect(analysePhone({ selected: 'RU', text: '+7' }).country).toBe('intl');
});

it('не отбрасывает вторую начальную восьмёрку из номера неподходящей длины', () => {
	expect(analysePhone({ selected: 'RU', text: '889000000000' }).error).toBe('length');
});

it('не выдаёт первую страну за достоверную, если несколько планов подходят одинаково', () => {
	for (const text of ['+1 800 555-0143', '+61' + examples.AU, '+44' + examples.IM]) {
		expect(analysePhone({ selected: 'RU', text })).toMatchObject({
			phone: phoneDigits(text),
			country: 'intl'
		});
	}
	expect(analysePhone({ selected: 'CA', manual: true, text: '+1 800 555-0143' }).country).toBe(
		'CA'
	);
	expect(analysePhone({ selected: 'AU', text: examples.AU }).country).toBe('AU');
});

it('при автоматическом разборе не приписывает справочным примерам чужую страну', () => {
	const mismatches: string[] = [];
	for (const { id, code } of phoneCountries) {
		const phone = code + examples[id];
		const result = analysePhone({ selected: 'none', text: '+' + phone });
		if (
			result.error ||
			result.phone !== phone ||
			(result.country !== id && result.country !== 'intl')
		)
			mismatches.push(id + ' → ' + result.country);
	}
	expect(mismatches).toEqual([]);
});

it('не приписывает общий бесплатный диапазон +7 800 одной стране', () => {
	for (const text of ['+7 800 555 01 43', '8 800 555 01 43'])
		expect(analysePhone({ selected: 'RU', text })).toMatchObject({
			phone: '78005550143',
			country: 'intl'
		});
});

it.each([
	'12-34-56 12-34-56',
	'8 (900) 000-00-00 8 (901) 000-00-01',
	'8 900 000 00 00 8 901 000 00 01',
	'123456 12-34-56'
])('без префикса распознаёт два самостоятельно оформленных телефона %s', (text) => {
	expect(analysePhone({ selected: 'none', text }).error).toBe('multiple');
});

it('повторно принимает полный номер с длиной выбранного региона при общем коде', () => {
	const local = analysePhone({ selected: 'CA', text: '5550143' });
	expect(local).toMatchObject({ phone: '15550143', country: 'CA' });
	for (const manual of [true, false]) {
		const full = analysePhone({ selected: 'CA', text: '+1 5550143', manual });
		expect(full.error).toBeUndefined();
		expect(full).toMatchObject({ phone: local.phone, country: 'CA' });
	}
	expect(analysePhone({ selected: 'US', text: '+1 5550143' }).error).toBe('length');
});

it('принимает длинные номера в штатном формате справочника', () => {
	for (const [country, code] of [
		['JP', '81'],
		['ID', '62']
	] as const) {
		const phone = code + '1'.repeat(17);
		const text = formatPhone(phone, country);
		const result = analysePhone({ selected: 'RU', text });
		expect(result.error).toBeUndefined();
		expect(result.phone).toBe(phone);
	}
});
