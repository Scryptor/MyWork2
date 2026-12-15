import type { ChecklistItem } from '$api/ChecklistItem';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import type { ChecklistOutline } from '$api/ChecklistOutline';
import type { ChecklistPosition } from '$api/ChecklistPosition';
import { normalizeSearch } from '#lib/format/search.js';
import { suggestTemplate } from './devices.js';
import { portShapes } from './ports.js';

export const outlines = {
	phone: 'Телефон',
	laptop: 'Ноутбук',
	tablet: 'Планшет',
	console: 'Игровая приставка',
	desktop: 'Системный блок',
	display: 'Монитор / телевизор',
	watch: 'Часы',
	headphones: 'Футляр наушников',
	speaker: 'Колонка',
	camera: 'Камера / регистратор',
	universal: 'Универсальный'
} satisfies Record<ChecklistOutline, string>;

export function outlineFor(template: ChecklistTemplate, deviceType?: string): ChecklistOutline {
	if (template.outline) return template.outline;
	if (template.id !== 'universal' && Object.hasOwn(outlines, template.id))
		return template.id as ChecklistOutline;
	return suggestTemplate(deviceType || template.device?.device_type || '');
}

export const sides = [
	{ key: 'left', title: 'Слева' },
	{ key: 'right', title: 'Справа' },
	{ key: 'front', title: 'Спереди' },
	{ key: 'back', title: 'Сзади' },
	{ key: 'top', title: 'Сверху' },
	{ key: 'bottom', title: 'Снизу' }
] as const;
export type Side = ChecklistPosition['side'];
type Counts = Record<Side, number>;
export const itemLimit = 48;

export function isPort(item: ChecklistItem) {
	return portShapes.has(item.icon);
}

// Старые формы: читаем только служебный суффикс, произвольные подписи «USB справа» не разбираем.
function location(item: ChecklistItem) {
	if (!isPort(item)) return;
	const match = /^(.+) · ([а-я]+)(?: ([1-9]\d?))?$/.exec(item.label);
	const suffix = match && sides.find((s) => s.title.toLowerCase() === match[2]);
	const side = item.position?.side || suffix?.key;
	if (side)
		return { name: suffix ? match![1]! : item.label, side, number: Number(match?.[3] ?? 1) };
}

export function portName(item: ChecklistItem) {
	return location(item)?.name ?? item.label;
}

export function hasPosition(item: ChecklistItem) {
	return !!location(item);
}

export function samePortPosition(a: ChecklistItem, b: ChecklistItem) {
	if (a.icon !== b.icon || a.group !== b.group) return false;
	const x = location(a);
	const y = location(b);
	return !!x && !!y && x.name === y.name && x.side === y.side && x.number === y.number;
}

// Общее название заменяется конкретными гнёздами. Без номера на стороне подразумевается первое.
export function duplicateCheck(a: ChecklistItem, b: ChecklistItem) {
	if (normalizeSearch(a.group) !== normalizeSearch(b.group)) return false;
	if (normalizeSearch(a.label) === normalizeSearch(b.label)) return true;
	if (!isPort(a) || !isPort(b) || normalizeSearch(portName(a)) !== normalizeSearch(portName(b)))
		return false;
	const x = location(a);
	const y = location(b);
	return !x || !y || (x.side === y.side && x.number === y.number);
}

function related(item: ChecklistItem, items: ChecklistItem[]) {
	const name = portName(item);
	return items.filter(
		(entry) =>
			entry.key === item.key ||
			(entry.icon === item.icon && entry.group === item.group && location(entry)?.name === name)
	);
}

export function portCounts(item: ChecklistItem, items: ChecklistItem[]): Counts {
	const counts = { left: 0, right: 0, front: 0, back: 0, top: 0, bottom: 0 };
	for (const entry of related(item, items)) {
		const side = location(entry)?.side;
		if (side) counts[side]++;
	}
	return counts;
}

function freeOffset(offsets: number[], low = 0, high = 10000, slots = 1) {
	const taken = offsets.filter((d) => d > low && d < high).sort((a, b) => a - b);
	let start = low,
		gap = -1,
		center = low;
	for (const end of [...taken, high]) {
		if (end - start > gap) {
			gap = end - start;
			center = Math.round(start + (end - start) / (slots + 1));
		}
		start = end;
	}
	return center;
}

// Точные места не зависят от соседей. Старые подписи без координат читаем в порядке нумерации.
export function portPositions(items: ChecklistItem[]) {
	const result = new Map<string, ChecklistPosition>();
	for (const { key: side } of sides) {
		const row = items
			.filter((i) => location(i)?.side === side)
			.sort((a, b) => location(a)!.number - location(b)!.number);
		const taken: number[] = [];
		for (const i of row) {
			if (!i.position) continue;
			result.set(i.key, i.position);
			taken.push(i.position.offset);
		}
		if (!taken.length) {
			row.forEach((i, n) =>
				result.set(i.key, { side, offset: Math.round((10000 * (n + 1)) / (row.length + 1)) })
			);
			continue;
		}
		for (const item of row) {
			if (item.position) continue;
			const peers = related(item, row);
			const index = peers.indexOf(item);
			const low = result.get(peers[index - 1]?.key ?? '')?.offset ?? 0;
			const next = peers.findIndex((i, n) => n > index && i.position);
			const high = peers[next]?.position?.offset ?? 10000;
			const slots = (next < 0 ? peers.length : next) - index;
			const offset = freeOffset(taken, low, high, slots);
			result.set(item.key, { side, offset });
			taken.push(offset);
		}
	}
	return result;
}

export function changeSide(items: ChecklistItem[], key: string, side: Side) {
	const row = Array.from(portPositions(items).values()).filter((p) => p.side === side);
	return movePort(items, key, { side, offset: freeOffset(row.map((p) => p.offset)) });
}

function labelFor(name: string, side: Side, number?: number) {
	const title = sides.find((s) => s.key === side)!.title.toLowerCase();
	return name + ' · ' + title + (number ? ' ' + number : '');
}

export function portCopyLabel(item: ChecklistItem, items: ChecklistItem[]) {
	const port = location(item);
	if (!port) return;
	const taken = new Set<number>();
	for (const entry of related(item, items)) {
		const other = location(entry);
		if (other?.side === port.side) taken.add(other.number);
	}
	let number = 1;
	while (taken.has(number)) number++;
	return labelFor(port.name, port.side, number);
}

// Явная перестановка меняет нумерацию на затронутых гранях, но не ключи и не порядок проверок в форме.
export function movePort(items: ChecklistItem[], key: string, position: ChecklistPosition) {
	const item = items.find((i) => i.key === key)!;
	const from = location(item)?.side;
	const positions = portPositions(items);
	positions.set(key, position);
	const group = related(item, items);
	const changed = new Map<string, ChecklistItem>();
	for (const side of new Set([from, position.side])) {
		if (!side) continue;
		const row = group
			.filter((i) => positions.get(i.key)?.side === side)
			.sort((a, b) => positions.get(a.key)!.offset - positions.get(b.key)!.offset);
		row.forEach((entry, index) => {
			const label = labelFor(portName(item), side, row.length > 1 ? index + 1 : undefined);
			changed.set(entry.key, { ...entry, label, position: positions.get(entry.key)! });
		});
	}
	return items.map((i) => changed.get(i.key) ?? i);
}

export function positionError(candidate: ChecklistItem[], others: ChecklistItem[]) {
	if (candidate.some((i) => Array.from(i.label).length > 40))
		return 'Сократите название пункта. Вместе с расположением оно должно занимать до 40 символов.';
	if (
		candidate.some((i) => others.some((other) => other.key !== i.key && duplicateCheck(other, i)))
	)
		return 'В разделе уже есть пункт с таким названием. Измените название или расположение.';
	return '';
}

function newPortKey() {
	// На телефоне при подключении по HTTP crypto.randomUUID может отсутствовать.
	const bytes = crypto.getRandomValues(new Uint8Array(16));
	return 'port-' + Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

export function arrangePorts(
	item: ChecklistItem,
	items: ChecklistItem[],
	counts: Partial<Counts>,
	original: ChecklistItem[] = items,
	placed: ChecklistItem[] = original
) {
	const group = related(item, items);
	const others = items.filter((entry) => !group.includes(entry));
	const preview: ChecklistItem[] = [];
	const total = sides.reduce((n, side) => n + (counts[side.key] ?? 0), 0);
	const full = total + others.length >= itemLimit;
	const fail = (error: string) => ({ updated: items, preview, full, error });
	if (total + others.length > itemLimit) return fail('В чек-листе может быть не более 48 пунктов.');
	const name = portName(item);
	const refine = total === 1 && group.length === 1 && !location(item);
	for (const side of sides) {
		const count = counts[side.key] ?? 0;
		const previous = group.filter((entry) => location(entry)?.side === side.key);
		if (previous.length === count) {
			preview.push(...previous);
			continue;
		}
		// После удаления гнёзд № 1 и № 2 заполнение свободных номеров не меняет № 3.
		const numbers = previous.map((entry) => location(entry)!.number).sort((a, b) => a - b);
		const keep = new Set(numbers.slice(0, count));
		for (let n = 1; keep.size < count; n++) keep.add(n);
		for (const number of [...keep].sort((a, b) => a - b)) {
			const label = labelFor(name, side.key, count > 1 || number > 1 ? number : undefined);
			const old = previous.find((entry) => location(entry)?.number === number);
			const key = old?.key ?? (refine ? item.key : newPortKey());
			preview.push(old ? { ...old, label } : { key, label, group: item.group, icon: item.icon });
		}
	}
	if (!total)
		preview.push(
			location(item) ? { group: item.group, icon: item.icon, label: name, key: newPortKey() } : item
		);
	const error = positionError(preview, others);
	if (error) return fail(error);
	// Распределяем счётчиком только новые точки. Явно расставленные и старые гнёзда остаются на месте.
	const automatic = preview.filter(
		(entry) => hasPosition(entry) && !placed.some((i) => i.key === entry.key && hasPosition(i))
	);
	const positions = portPositions([
		...others,
		...preview.map((i) => (automatic.includes(i) ? { ...i, position: undefined } : i))
	]);
	for (let n = 0; n < preview.length; n++) {
		const entry = preview[n]!;
		const position = automatic.includes(entry) ? positions.get(entry.key) : undefined;
		// Первое «+» уточняет общее гнездо. После второго оно уже не соответствует единственному ответу.
		const split = total > 1 && original.some((i) => i.key === entry.key && !hasPosition(i));
		if (split || position)
			preview[n] = {
				...entry,
				...(position ? { position } : {}),
				...(split ? { key: newPortKey() } : {})
			};
	}
	const at = items.indexOf(group[0]!);
	const updated = [...others.slice(0, at), ...preview, ...others.slice(at)];
	return { updated, preview, full, error: '' };
}
