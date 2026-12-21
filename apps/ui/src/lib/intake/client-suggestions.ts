import type { Client } from '$api/Client';
import type { ClientSuggestionField } from '$api/ClientSuggestionField';
import { displayName, formatPhone, normalizeSearch, phoneDigits } from '#lib/format/index.js';
import type { ClientPhone } from '$api/ClientPhone';
import { phoneKey } from '#lib/format/phone.js';
import { phoneRegion } from '#lib/settings/phone-countries.js';
import { ru } from '#lib/i18n/ru.js';

interface Part {
	text: string;
	match: boolean;
}

function parts(text: string, ranges: [number, number][]): Part[] {
	const result: Part[] = [];
	let end = 0;
	for (const [from, to] of ranges.sort((a, b) => a[0] - b[0])) {
		if (to <= end) continue;
		if (from > end) result.push({ text: text.slice(end, from), match: false });
		if (from <= end && result.at(-1)?.match) result[result.length - 1]!.text += text.slice(end, to);
		else result.push({ text: text.slice(Math.max(from, end), to), match: true });
		end = to;
	}
	if (end < text.length) result.push({ text: text.slice(end), match: false });
	return result;
}

function nameParts(name: string, query: string): Part[] {
	const key = normalizeSearch(name);
	const ranges: [number, number][] = [];
	for (const word of normalizeSearch(query).split(' ').filter(Boolean)) {
		let from = key.indexOf(word);
		while (from !== -1) {
			ranges.push([from, from + word.length]);
			from = key.indexOf(word, from + word.length);
		}
	}
	return parts(name, ranges);
}

/** Разбор совпадает с phone_suggestion_ids. Отмечаем только набранные цифры. */
function phoneParts(row: ClientPhone, query: string, selected?: string): Part[] | undefined {
	const digits = phoneDigits(row.phone);
	const key = phoneKey(digits, row.country);
	const raw = phoneDigits(query);
	const plus = query.startsWith('+');
	const code = selected && phoneRegion(selected)?.code;
	const mobile = /^[78]9/.test(raw);
	let match = raw;
	let start = 0;
	if (/^\d{10}$/.test(key)) {
		if ((plus && !raw.startsWith('7')) || (!plus && selected && code !== '7')) return;
		const prefix = raw.replace(/^[78]/, '');
		if (prefix && key.startsWith(prefix)) match = prefix;
		else if (plus || mobile || !key.startsWith(raw)) return;
		start = 1;
	} else if (plus) {
		if ((!key.startsWith('+') && !(key.startsWith('=') && !row.country)) || !digits.startsWith(raw))
			return;
	} else if (
		code &&
		digits.startsWith(code + raw) &&
		(key.startsWith('+') || (code !== '7' && !row.country && key.startsWith('=')))
	) {
		start = code.length;
	} else if ((selected && key.startsWith('+')) || (!selected && mobile) || !digits.startsWith(raw))
		return;
	if (!match) return;
	const text = formatPhone(digits, row.country);
	const positions = Array.from(text.matchAll(/\d/g), (m) => m.index);
	return parts(text, [[positions[start]!, positions[start + match.length - 1]! + 1]]);
}

export function clientSuggestion(
	client: Client,
	field: ClientSuggestionField,
	query: string,
	selected?: string
) {
	const name = displayName(client.full_name.normalize('NFC')) || ru.intake.noName;
	if (field === 'phone') {
		for (const phone of client.phones) {
			const matching = phoneParts(phone, query, selected);
			if (matching) return { primary: matching, detail: name };
		}
	}
	const main = client.phones[0];
	return {
		primary: nameParts(name, query),
		detail: main ? formatPhone(phoneDigits(main.phone), main.country) : ''
	};
}
