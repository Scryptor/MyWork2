import { parsePhoneNumberFromString } from 'libphonenumber-js/max';

export function phoneDigits(input: string): string {
	return input.replace(/\D/g, '');
}

/** Страна отсутствует у ранее записанных телефонов. См. mw_domain::phone::key. */
export function phoneKey(input: string, country?: string | null): string {
	const digits = phoneDigits(input);
	if (!digits) return '';
	if (!country && digits.length === 10) return digits;
	if (
		digits.length === 11 &&
		(!country ? /^[78]/.test(digits) : country !== 'none' && digits.startsWith('7'))
	)
		return digits.slice(1);
	if (country && country !== 'none') return '+' + digits;
	return digits.length >= 10 ? '=' + digits : digits;
}

export function formatPhone(digits: string, country?: string | null): string {
	if (!digits || country === 'none') return digits;
	if (country && !/^7\d{10}$/.test(digits)) {
		if (/^1\d{10}$/.test(digits))
			return '+1 ' + digits.slice(1, 4) + ' ' + digits.slice(4, 7) + '-' + digits.slice(7);
		const parsed = parsePhoneNumberFromString('+' + digits);
		if (!parsed || parsed.number !== '+' + digits) return '+' + digits;
		const shown = parsed.formatInternational();
		return phoneDigits(shown) === digits ? shown : '+' + digits;
	}
	let d = digits;
	if (d.length === 11 && (d.startsWith('7') || d.startsWith('8'))) d = d.slice(1);
	if (d.length === 10) return `+7 ${d.slice(0, 3)} ${d.slice(3, 6)}-${d.slice(6, 8)}-${d.slice(8)}`;
	if (digits.length === 6) return `${digits.slice(0, 2)}-${digits.slice(2, 4)}-${digits.slice(4)}`;
	return digits;
}

export function dialNumber(digits: string, country?: string | null): string {
	if (!digits || country === 'none') return digits;
	if (country) return '+' + digits;
	let d = digits;
	if (d.length === 11 && (d.startsWith('7') || d.startsWith('8'))) d = d.slice(1);
	return d.length === 10 ? `+7${d}` : digits;
}
