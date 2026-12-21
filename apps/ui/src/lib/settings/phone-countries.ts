import {
	getCountries,
	getCountryCallingCode,
	Metadata,
	PhoneNumber,
	type CountryCode
} from 'libphonenumber-js/max';
import { normalizeSearch } from '#lib/format/search.js';
import { ru } from '#lib/i18n/ru.js';

const t = ru.phoneCountry;
const names = new Intl.DisplayNames('ru', { type: 'region' });
const plan = new Metadata();

function region(id: CountryCode) {
	const code = getCountryCallingCode(id);
	const name = names.of(id) ?? id;
	plan.selectNumberingPlan(id);
	const lengths = plan.numberingPlan!.possibleLengths();
	const flag = String.fromCodePoint(...Array.from(id, (char) => char.charCodeAt(0) - 65 + 0x1f1e6));
	const search = normalizeSearch([name, t.aliases[id], id].join(' '));
	return { id, name, code, lengths, flag, search };
}

export const phoneCountries = getCountries()
	.map(region)
	.sort((a, b) => a.name.localeCompare(b.name, 'ru'));
const byId = new Map<string, ReturnType<typeof region>>(
	phoneCountries.map((item) => [item.id, item])
);
export const phoneRegion = (id: string) => byId.get(id);

const byCode = new Map<string, CountryCode[]>();
for (const { id, code } of phoneCountries) {
	const group = byCode.get(code) ?? [];
	group.push(id);
	byCode.set(code, group);
}

/** Библиотека при нескольких совпадениях возвращает первое, например США
 * для бесплатного +1 800. Проверяем тип номера по плану каждого региона.
 * Отсутствие известного типа не мешает ввести номер допустимой длины. */
export function ambiguousRegion(number: PhoneNumber): boolean {
	const regions = byCode.get(number.countryCallingCode);
	if (!regions || regions.length < 2) return false;
	const probe = new PhoneNumber(number.number);
	let matched = false;
	for (const id of regions) {
		probe.country = id;
		if (!probe.getType()) continue;
		if (matched) return true;
		matched = true;
	}
	return false;
}

const none = { id: 'none', name: t.none, code: '', flag: '', search: normalizeSearch(t.none) };
const options = [none, ...phoneCountries];

export function countryOptions(text: string, selected: string) {
	const words = normalizeSearch(text).split(' ').filter(Boolean);
	const matches = options.filter((item) =>
		words.every((word) =>
			/^\+?\d+$/.test(word)
				? item.code.startsWith(word.replace('+', ''))
				: item.search.includes(word)
		)
	);
	const current = matches.findIndex((item) => item.id === selected);
	if (current > 0) matches.unshift(...matches.splice(current, 1));
	return matches;
}

export function countryLabel(id: string, code: string = phoneRegion(id)?.code ?? '') {
	if (!code) return t.none;
	return (phoneRegion(id)?.name ?? t.international) + ' (+' + code + ')';
}
