import type { StockCompatibleDevice as Device } from '$api/StockCompatibleDevice';
import type { StockItem } from '$api/StockItem';
import { matchesQuery, normalizeSearch } from '#lib/format/search.js';

export const deviceName = ({ brand, model }: Device) =>
	[brand.trim(), model.trim()].filter(Boolean).join(' ');
export const deviceList = (devices: Device[] = []) => devices.map(deviceName).join(', ');
const key = (d: Device) => JSON.stringify([normalizeSearch(d.brand), normalizeSearch(d.model)]);

export function additionalDevices(primary: Device, devices: Device[]) {
	const seen = new Set([key(primary)]);
	return devices.filter((d) => {
		const id = key(d);
		if (seen.has(id)) return false;
		seen.add(id);
		return true;
	});
}

export function deviceGroups(primary: Device, devices: Device[]) {
	const groups = new Map<string, { brand: string; main: string; extras: Device[] }>();
	if (primary.brand || primary.model)
		groups.set(normalizeSearch(primary.brand), {
			brand: primary.brand,
			main: primary.model,
			extras: []
		});
	for (const d of additionalDevices(primary, devices)) {
		const id = normalizeSearch(d.brand);
		const group = groups.get(id) ?? { brand: d.brand, main: '', extras: [] };
		group.extras.push(d);
		groups.set(id, group);
	}
	return [...groups.values()];
}

/** Подпись результата точного подбора. Одна модель может быть у нескольких брендов. */
export function matchingDevices(item: StockItem, brand: string, model: string) {
	const b = normalizeSearch(brand),
		m = normalizeSearch(model);
	return [item, ...(item.compatibility ?? [])]
		.filter((d) => normalizeSearch(d.model) === m && (!b || normalizeSearch(d.brand) === b))
		.map((d) => deviceCaption(item, d))
		.filter(Boolean)
		.join(', ');
}

const containsPhrase = (text: string, phrase: string) =>
	!!phrase && ` ${text} `.includes(` ${phrase} `);

/** В короткой строке важнее число совпавших слов, затем полная модель, затем основная пара. */
export function searchDevice(item: StockItem, query: string) {
	const normalized = normalizeSearch(query);
	if (!normalized) return '';
	const words = normalized.split(' ');
	let best: Device | undefined;
	let score = 0;
	let exact = false;
	for (const d of [item, ...(item.compatibility ?? [])]) {
		const text = normalizeSearch(deviceName(d));
		const count = words.filter((word) => text.includes(word)).length;
		if (!count || count < score) continue;
		const fullModel = containsPhrase(normalized, normalizeSearch(d.model));
		if (count > score || (!exact && fullModel)) {
			score = count;
			exact = fullModel;
			best = d;
		}
	}
	// При частичном совпадении с основной моделью достаточно видимых слов наименования.
	if (best === item && !exact && matchesQuery(item.display_name, query)) return '';
	return best ? deviceCaption(item, best) : '';
}
function deviceCaption(item: StockItem, device: Device) {
	const label = deviceName(device);
	const name = normalizeSearch(item.display_name);
	// В «Экран Samsung A515 Plus» написана основная модель, а не дополнительная A515.
	const primary = normalizeSearch(deviceName(item));
	if (
		device !== item &&
		containsPhrase(name, primary) &&
		containsPhrase(primary, normalizeSearch(label))
	)
		return label;
	return containsPhrase(name, normalizeSearch(label)) ? '' : label;
}

export function suggestions(values: string[]) {
	const seen = new Set<string>();
	return values
		.filter((value) => {
			const id = normalizeSearch(value);
			if (!id || seen.has(id)) return false;
			seen.add(id);
			return true;
		})
		.map((value) => ({ value }));
}
