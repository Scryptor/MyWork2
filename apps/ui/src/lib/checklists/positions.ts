import type { ChecklistItem } from '$api/ChecklistItem';
import { normalizeSearch } from '#lib/format/search.js';
import { portShapes } from './ports.js';

export const sides = [
	{ key: 'left', title: 'Слева' },
	{ key: 'right', title: 'Справа' },
	{ key: 'front', title: 'Спереди' },
	{ key: 'back', title: 'Сзади' },
	{ key: 'top', title: 'Сверху' },
	{ key: 'bottom', title: 'Снизу' }
] as const;
type Side = (typeof sides)[number]['key'];
type Counts = Record<Side, number>;
export const itemLimit = 48;

export function isPort(item: ChecklistItem) {
	return portShapes.has(item.icon);
}

// Сторона хранится в печатном названии. Произвольные подписи вроде «USB справа» оставляем как есть.
function position(item: ChecklistItem) {
	const match = /^(.+) · ([а-я]+)(?: ([1-9]\d?))?$/.exec(item.label);
	if (!match || !isPort(item)) return;
	const side = sides.find((s) => s.title.toLowerCase() === match[2]);
	if (side) return { name: match[1]!, side: side.key, number: Number(match[3] ?? 1) };
}

export function portName(item: ChecklistItem) {
	return position(item)?.name ?? item.label;
}

export function samePortPosition(a: ChecklistItem, b: ChecklistItem) {
	if (a.icon !== b.icon || a.group !== b.group) return false;
	const x = position(a);
	const y = position(b);
	return !!x && !!y && x.name === y.name && x.side === y.side && x.number === y.number;
}

// Общее название заменяется конкретными гнёздами. Без номера на стороне подразумевается первое.
export function duplicateCheck(a: ChecklistItem, b: ChecklistItem) {
	if (normalizeSearch(a.group) !== normalizeSearch(b.group)) return false;
	if (normalizeSearch(a.label) === normalizeSearch(b.label)) return true;
	if (!isPort(a) || !isPort(b) || normalizeSearch(portName(a)) !== normalizeSearch(portName(b)))
		return false;
	const x = position(a);
	const y = position(b);
	return !x || !y || (x.side === y.side && x.number === y.number);
}

function related(item: ChecklistItem, items: ChecklistItem[]) {
	const name = portName(item);
	return items.filter(
		(entry) =>
			entry.key === item.key ||
			(entry.icon === item.icon && entry.group === item.group && position(entry)?.name === name)
	);
}

export function portCounts(item: ChecklistItem, items: ChecklistItem[]): Counts {
	const counts = { left: 0, right: 0, front: 0, back: 0, top: 0, bottom: 0 };
	for (const entry of related(item, items)) {
		const location = position(entry);
		if (location) counts[location.side]++;
	}
	return counts;
}

export function arrangePorts(item: ChecklistItem, items: ChecklistItem[], counts: Partial<Counts>) {
	const group = related(item, items);
	const others = items.filter((entry) => !group.includes(entry));
	const preview: ChecklistItem[] = [];
	const total = sides.reduce((n, side) => n + (counts[side.key] ?? 0), 0);
	const full = total + others.length >= itemLimit;
	const fail = (error: string) => ({ updated: items, preview, full, error });
	if (total + others.length > itemLimit) return fail('В чек-листе может быть не более 48 пунктов.');
	const used = new Set(items.map((i) => i.key));
	function freeKey(base: string) {
		let key = base;
		let index = 2;
		while (used.has(key)) key = base + '-' + index++;
		used.add(key);
		return key;
	}
	const name = portName(item);
	for (const side of sides) {
		const count = counts[side.key] ?? 0;
		const previous = group.filter((entry) => position(entry)?.side === side.key);
		// После ручного удаления первого гнезда на этой стороне мог остаться только второй номер.
		if (previous.length === count) {
			preview.push(...previous);
			continue;
		}
		// Заполняем свободные номера, при уменьшении убираем последние. Если остался только
		// номер 3, добавление гнезда не должно сбросить результат третьего или превратить его в № 2.
		const numbers = previous.map((entry) => position(entry)!.number).sort((a, b) => a - b);
		const keep = new Set(numbers.slice(0, count));
		for (let n = 1; keep.size < count; n++) keep.add(n);
		for (const number of [...keep].sort((a, b) => a - b)) {
			const label =
				name + ' · ' + side.title.toLowerCase() + (count > 1 || number > 1 ? ' ' + number : '');
			// Ключ связывает проверку с результатом. Оставляем его только у того же физического гнезда.
			const old = previous.find((entry) => position(entry)?.number === number);
			const key = old?.key ?? freeKey(item.icon + '-' + side.key + '-' + number);
			preview.push({ ...item, label, key });
		}
	}
	if (!total)
		preview.push(position(item) ? { ...item, label: name, key: freeKey(item.icon) } : item);
	if (preview.some((i) => Array.from(i.label).length > 40))
		return fail(
			'Сократите название пункта. Вместе с расположением оно должно занимать до 40 символов.'
		);
	if (preview.some((i) => others.some((other) => duplicateCheck(other, i))))
		return fail('В разделе уже есть пункт с таким названием. Измените название или расположение.');
	const at = items.indexOf(group[0]!);
	const updated = [...others.slice(0, at), ...preview, ...others.slice(at)];
	return { updated, preview, full, error: '' };
}
