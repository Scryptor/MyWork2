import type { Client } from '$api/Client';
import type { ClientSuggestionField } from '$api/ClientSuggestionField';
import { displayName, formatPhone, normalizeSearch, phoneDigits } from '#lib/format/index.js';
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

/** Те же два условия, что у Core::suggest_clients: префикс национального номера или всего номера. */
function phoneParts(phone: string, query: string): Part[] | undefined {
	const digits = phoneDigits(phone);
	const raw = phoneDigits(query);
	const plus = query.trimStart().startsWith('+');
	const national = /^[78]\d{10}$/.test(digits) ? digits.slice(1) : digits;
	const domestic = national.length === 10;
	const mobile = /^[78]9/.test(raw);
	let match: string;
	if (domestic) {
		if (plus && !raw.startsWith('7')) return;
		const prefix = raw.replace(/^[78]/, '');
		if (prefix && national.startsWith(prefix)) match = prefix;
		else if (!plus && !mobile && national.startsWith(raw)) match = raw;
		else return;
	} else {
		if ((plus && raw.startsWith('7')) || (!plus && mobile) || !digits.startsWith(raw)) return;
		match = raw;
	}
	if (!match) return;
	const text = formatPhone(digits);
	const digitPositions = Array.from(text.matchAll(/\d/g), (m) => m.index);
	const start = domestic ? 1 : 0;
	const length = match.length;
	return parts(text, [[digitPositions[start]!, digitPositions[start + length - 1]! + 1]]);
}

export function clientSuggestion(client: Client, field: ClientSuggestionField, query: string) {
	const name = displayName(client.full_name.normalize('NFC')) || ru.intake.noName;
	if (field === 'phone') {
		for (const phone of client.phones) {
			const matching = phoneParts(phone.phone, query);
			if (matching) return { primary: matching, detail: name };
		}
	}
	const main = client.phones[0];
	return {
		primary: nameParts(name, query),
		detail: main ? formatPhone(phoneDigits(main.phone)) : ''
	};
}
