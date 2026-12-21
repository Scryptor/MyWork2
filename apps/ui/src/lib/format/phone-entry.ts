import type { ClientPhone } from '$api/ClientPhone';
import { AsYouType, parsePhoneNumberFromString } from 'libphonenumber-js/max';
import { ambiguousRegion, phoneRegion } from '#lib/settings/phone-countries.js';
import { dialNumber, formatPhone, phoneDigits } from './phone.js';

/** Выбор строки и введённый текст, включая явный «+», живут только в черновике. */
export interface PhoneEntry {
	selected: string;
	manual?: boolean;
	text: string;
}

export type PhoneDraft = ClientPhone & { entry?: PhoneEntry; rejectedPaste?: true };
export type PhoneError = 'code' | 'length' | 'local' | 'multiple';

export interface PhoneAnalysis {
	phone: string;
	country: string;
	code: string;
	national: string;
	query: string;
	queryCountry?: string;
	error?: PhoneError;
}

export function multipleNumbers(text: string, selected: string) {
	const input = text.trim();
	if (!/^\+?[\d ()\t\u00a0\u202f.\u2010-\u2014-]*$/.test(input)) return true;
	const groups = input.split(/\s+/);
	if (groups.length < 2) return false;
	// Два городских телефона с дефисами или два полных номера через пробел.
	if (input.split('(').length > 2) return true;
	if (
		phoneDigits(input).length <= 17 &&
		groups.filter((part) => phoneDigits(part).length >= 5).length < 2
	)
		return false;
	// Например, индийский мобильный сам форматируется двумя группами по пять.
	// Принимаем такие группы только в штатной записи выбранного плана.
	if (!input.startsWith('+') && selected === 'none') return true;
	const parsed = parsePhoneNumberFromString(input, {
		defaultCountry: phoneRegion(selected)?.id,
		extract: false
	});
	if (!parsed?.isPossible()) return true;
	const formatted = parsed.formatInternational();
	const expected = input.startsWith('+')
		? formatted
		: formatted.slice(parsed.countryCallingCode.length + 2);
	return input.replace(/\s+/g, ' ') !== expected;
}

function internationalPrefix(digits: string) {
	const number = new AsYouType();
	number.input('+' + digits);
	return number;
}

/** Зона +7 общая. При неоднозначном префиксе не назначаем страну по первой цифре. */
function sharedRegion(code: string, national: string, inferred?: string) {
	if (code === '7') {
		if (/^[067]/.test(national)) return 'KZ';
		if (/^[23459]/.test(national)) return 'RU';
		if (national.startsWith('1')) return 'intl';
	}
	return inferred ?? 'intl';
}

export function analysePhone(entry: PhoneEntry): PhoneAnalysis {
	const { selected, manual } = entry;
	const text = entry.text.trim();
	const digits = phoneDigits(text);
	const explicit = text.startsWith('+');
	const region = phoneRegion(selected);
	const prefix = explicit ? internationalPrefix(digits) : undefined;
	const code = (prefix ? prefix.getCallingCode() : region?.code) ?? '';
	const raw = explicit ? digits.slice(code.length) : digits;
	const base = {
		phone: digits,
		country:
			explicit && !(manual && region?.code === code)
				? sharedRegion(code, raw, prefix?.getCountry())
				: selected,
		code,
		national: raw,
		query: explicit ? '' : digits,
		queryCountry: explicit ? undefined : selected
	};
	if (!text) return base;
	if (multipleNumbers(text, selected)) return { ...base, query: '', error: 'multiple' };
	if (!explicit && selected === 'none')
		return digits.length >= 5 ? base : { ...base, error: 'local' };
	if (!code) return { ...base, error: 'code' };
	// Снимаем 7/8 только у полного одиннадцатизначного номера. В частности, 812 — код города.
	const domestic = !explicit && code === '7';
	const input = domestic
		? '+' + code + digits.replace(/^[78](?=\d{10}$)/, '')
		: explicit
			? '+' + digits
			: digits;
	const parsed = parsePhoneNumberFromString(input, { defaultCountry: region?.id, extract: false });
	// Общий код без распознанного региона проверяется по первому плану (например, США).
	// Для выбранного региона применяем также его собственные допустимые длины.
	const regionalLength = explicit && region?.code === code && region.lengths.includes(raw.length);
	const possible =
		parsed &&
		parsed.countryCallingCode === code &&
		(parsed.isPossible() || regionalLength) &&
		(!(explicit || domestic) || parsed.number === input);
	if (!possible) {
		if (!explicit && digits.length >= 5 && digits.length <= 7) {
			return { ...base, country: 'none' };
		}
		return {
			...base,
			phone: raw ? digits : '',
			query: explicit && raw ? '+' + digits : base.query,
			error: 'length'
		};
	}
	const national = String(parsed.nationalNumber);
	let country = selected;
	if (
		(explicit || code === '7') &&
		!(manual && region?.code === code) &&
		!(regionalLength && !parsed.isPossible())
	) {
		country = ambiguousRegion(parsed) ? 'intl' : sharedRegion(code, national, parsed.country);
	}
	if (country !== 'intl' && !phoneRegion(country)?.lengths.includes(national.length)) {
		return { ...base, error: 'length' };
	}
	return {
		...base,
		phone: code + national,
		country,
		national,
		query: explicit ? '+' + code + national : domestic ? digits : national
	};
}

export function entryFor(row: PhoneDraft, defaultCountry: string): PhoneEntry {
	if (row.entry) return row.entry;
	if (!row.phone) return { text: '', selected: defaultCountry };
	const dial = dialNumber(row.phone, row.country);
	if (!dial.startsWith('+')) return { text: row.phone, selected: 'none' };
	return {
		text: dial,
		selected: row.country && row.country !== 'intl' ? row.country : defaultCountry,
		manual: !!row.country && row.country !== 'intl'
	};
}

/** Прошлые номера показываем в прежнем виде до первой правки. */
export function nationalText(entry: PhoneEntry, result: PhoneAnalysis, formatted: boolean): string {
	if (formatted && !result.error && result.phone) {
		const full = formatPhone(result.phone, result.country);
		return result.code && full.startsWith('+' + result.code)
			? full.slice(result.code.length + 1).trimStart()
			: full;
	}
	// При наборе 8… скрываем междугородный префикс лишь на экране. В исходном
	// вводе он понадобится, если сотрудник продолжит печатать.
	if (!result.error && result.code === '7' && /^[78]\d{10}$/.test(entry.text))
		return result.national;
	if (!result.code || !entry.text.trimStart().startsWith('+')) return entry.text;
	const positions = Array.from(entry.text.matchAll(/\d/g), (m) => m.index);
	return entry.text.slice(positions[result.code.length - 1]! + 1).trimStart();
}

export function phoneDraft(entry: PhoneEntry, note: string): PhoneDraft {
	const { phone, country } = analysePhone(entry);
	const { selected, text, manual } = entry;
	return {
		phone,
		note,
		...(phone ? { country } : {}),
		entry: { selected, text, ...(manual ? { manual: true } : {}) }
	};
}

export function clientPhone(row: ClientPhone): ClientPhone {
	return {
		phone: phoneDigits(row.phone),
		note: row.note.trim(),
		...(row.country ? { country: row.country } : {})
	};
}
