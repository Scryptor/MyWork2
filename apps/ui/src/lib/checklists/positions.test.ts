// @vitest-environment node
import { expect, it } from 'vitest';
import type { ChecklistItem } from '$api/ChecklistItem';
import {
	arrangePorts,
	changeSide,
	portPositions,
	movePort,
	hasPosition,
	outlineFor,
	isPort,
	samePortPosition,
	portCounts
} from './positions.js';

const usb: ChecklistItem = { key: 'usb-a', label: 'USB-A', icon: 'usb-a', group: 'Разъёмы' };
const hdmi: ChecklistItem = { key: 'hdmi', label: 'HDMI', icon: 'hdmi', group: 'Разъёмы' };
const labels = (items: ChecklistItem[]) => items.map((i) => i.label);

it('расставляет несколько одинаковых гнёзд на разных гранях вместо общей проверки', () => {
	const items = [hdmi, usb];
	const { updated } = arrangePorts(usb, items, {
		left: 2,
		right: 1,
		front: 1,
		back: 2,
		top: 1,
		bottom: 1
	});
	expect(labels(updated)).toEqual([
		'HDMI',
		'USB-A · слева 1',
		'USB-A · слева 2',
		'USB-A · справа',
		'USB-A · спереди',
		'USB-A · сзади 1',
		'USB-A · сзади 2',
		'USB-A · сверху',
		'USB-A · снизу'
	]);
	expect(updated.map((item) => item.key)).not.toContain('usb-a');
	expect(new Set(updated.map((item) => item.key)).size).toBe(9);
	expect(labels(items)).toEqual(['HDMI', 'USB-A']);
	expect(portCounts(updated[2]!, updated)).toEqual({
		left: 2,
		right: 1,
		front: 1,
		back: 2,
		top: 1,
		bottom: 1
	});
});

it('при переходе между одним и несколькими портами сохраняет только ту же сторону и тот же номер', () => {
	const first = arrangePorts(usb, [usb], { left: 1, right: 1 }).updated;
	const again = arrangePorts(first[1]!, first, { left: 2, back: 1 }).updated;
	expect(again[0]!.key).toBe(first[0]!.key);
	expect(samePortPosition(first[0]!, again[0]!)).toBe(true);
	expect(samePortPosition(first[0]!, again[1]!)).toBe(false);
	expect(samePortPosition(first[1]!, again[2]!)).toBe(false);
	expect(again.map((i) => i.key)).not.toContain(first[1]!.key);
	const reduced = arrangePorts(again[1]!, again, { left: 1 }).updated;
	expect(reduced).toEqual([first[0]]);
	const restored = arrangePorts(reduced[0]!, reduced, {}).updated;
	expect(labels(restored)).toEqual(['USB-A']);
	expect(restored[0]!.key).not.toBe(reduced[0]!.key);
	expect(samePortPosition(restored[0]!, reduced[0]!)).toBe(false);
});

it('сохраняет переименованные пункты, соседние группы, значки и свободные имена с указанием стороны', () => {
	const copy = { ...usb, key: 'a', label: 'USB-A справа' };
	const custom = { ...usb, key: 'b', label: 'USB-A · справа', group: 'Док-станция' };
	const renamed = { ...usb, key: 'c', label: 'Зарядка · слева' };
	const items = [copy, usb, custom, renamed];
	expect(arrangePorts(usb, items, { right: 1 }).updated).toEqual([
		copy,
		expect.objectContaining({ label: 'USB-A · справа', icon: 'usb-a', group: 'Разъёмы' }),
		custom,
		renamed
	]);
	expect(isPort(usb)).toBe(true);
	expect(isPort({ ...usb, icon: 'wifi' })).toBe(false);
	expect(samePortPosition(custom, { ...custom, label: 'Питание · справа' })).toBe(false);
});

it('не создаёт 49-й пункт, не обрезает длинное имя без спроса и не повторяет занятый ключ', () => {
	const full = [usb, ...Array.from({ length: 47 }, (_, i) => ({ ...hdmi, key: 'other-' + i }))];
	expect(arrangePorts(usb, full, { back: 1 }).updated).toHaveLength(48);
	expect(arrangePorts(usb, full, { back: 2 }).error).toMatch(/48/);
	const long = { ...usb, label: 'Щ'.repeat(40) };
	expect(arrangePorts(long, [long], { back: 1 }).error).toMatch(/40/);
	const occupied = { ...hdmi, key: arrangePorts(usb, [usb], { front: 1 }).updated[0]!.key };
	const result = arrangePorts(usb, [usb, occupied], { front: 1 });
	expect(result.updated[0]!.key).not.toBe(occupied.key);
});

it('не меняет номер на другой грани после ручной правки или удаления первого порта', () => {
	const second = { ...usb, key: 'second', label: 'USB-A · слева 2' };
	const initial = [second, hdmi];
	const { updated } = arrangePorts(second, initial, { left: 1, right: 1 });
	expect(updated[0]).toEqual(second);
	expect(labels(updated)).toEqual(['USB-A · слева 2', 'USB-A · справа', 'HDMI']);
});

it('добавление на той же грани сохраняет гнездо с номером 3 после удаления первого и второго', () => {
	const third = { ...usb, key: 'third', label: 'USB-A · слева 3' };
	const { updated } = arrangePorts(third, [third], { left: 2 });
	expect(updated).toHaveLength(2);
	expect(updated).toContainEqual(third);
	expect(updated[0]?.label).toBe('USB-A · слева 1');
	const reduced = arrangePorts(
		third,
		[third, { ...usb, key: 'fourth', label: 'USB-A · слева 4' }],
		{ left: 1 }
	);
	expect(reduced.updated).toEqual([third]);
});

it('уточняет расположение единственного гнезда с сохранением его ключа', () => {
	const { updated } = arrangePorts(usb, [usb], { left: 1 });
	expect(updated).toEqual([
		{ ...usb, label: 'USB-A · слева', position: { side: 'left', offset: 5000 } }
	]);
});

it('не возвращает ключ удалённого гнезда при повторном добавлении на то же место', () => {
	const first = arrangePorts(usb, [usb], { left: 2 }).updated;
	const removed = arrangePorts(first[0]!, first, { left: 1 }).updated;
	const again = arrangePorts(removed[0]!, removed, { left: 2 }).updated;
	expect(again[0]!.key).toBe(first[0]!.key);
	expect(again[1]!.key).not.toBe(first[1]!.key);
});

it('при чтении восстанавливает порядок старых номеров, не трогает произвольные подписи и снимок', () => {
	const first = { ...usb, key: 'first', label: 'USB-A · справа 1' };
	const third = { ...usb, key: 'third', label: 'USB-A · справа 3' };
	const custom = { ...hdmi, label: 'HDMI справа' };
	const items = [third, custom, first];
	const map = portPositions(items);
	expect(map.get('first')!.offset).toBeLessThan(map.get('third')!.offset);
	expect(map.get('third')!.side).toBe('right');
	expect(hasPosition(custom)).toBe(false);
	expect(map.has('hdmi')).toBe(false);
	expect(items.every((i) => i.position === undefined)).toBe(true);
	expect(labels(items)).toEqual(['USB-A · справа 3', 'HDMI справа', 'USB-A · справа 1']);
});

it('перенумеровывает по расположению только перемещённый тип, оставляя ключи на самих гнёздах', () => {
	const usbC = { ...usb, icon: 'usb-c', label: 'USB-C', group: 'Разъёмы' };
	const items = [
		{ ...usbC, key: 'upper', label: 'USB-C · слева 2', position: { side: 'left', offset: 7000 } },
		{ ...usbC, key: 'lower', label: 'USB-C · слева 1', position: { side: 'left', offset: 2000 } },
		{ ...hdmi, label: 'HDMI · слева 3' }
	] satisfies ChecklistItem[];
	const moved = movePort(items, 'lower', { side: 'left', offset: 9400 });
	expect(moved.find((i) => i.key === 'lower')?.label).toBe('USB-C · слева 2');
	expect(moved.find((i) => i.key === 'upper')?.label).toBe('USB-C · слева 1');
	expect(moved.find((i) => i.key === 'hdmi')).toEqual(items[2]);
	expect(items[1]!.label).toBe('USB-C · слева 1');
	const across = movePort(moved, 'lower', { side: 'back', offset: 500 });
	expect(across.find((i) => i.key === 'lower')?.label).toBe('USB-C · сзади');
	expect(across.find((i) => i.key === 'upper')?.label).toBe('USB-C · слева');
});

it('выбирает силуэт по явной настройке, встроенной форме или типу устройства', () => {
	const template = { id: 'custom', name: 'Колонка', items: [usb] };
	expect(outlineFor(template, 'Системный блок')).toBe('desktop');
	expect(outlineFor({ ...template, id: 'tablet' }, 'Системный блок')).toBe('tablet');
	expect(outlineFor({ ...template, id: 'tablet', outline: 'camera' }, 'Системный блок')).toBe(
		'camera'
	);
	expect(outlineFor(template)).toBe('universal');
});

it('вставляет новый порт между уже расставленными и не меняет порядок остальных', () => {
	const low = {
		...usb,
		key: 'first',
		label: 'USB-A · слева 1',
		position: { side: 'left', offset: 2000 }
	} as const;
	const high = {
		...usb,
		key: 'third',
		label: 'USB-A · слева 3',
		position: { side: 'left', offset: 8000 }
	} as const;
	const monitor = {
		...hdmi,
		label: 'HDMI · слева',
		position: { side: 'left', offset: 9400 }
	} as const;
	const { updated } = arrangePorts(low, [low, high, monitor], { left: 3 });
	expect(updated).toContainEqual(low);
	expect(updated).toContainEqual(high);
	expect(updated).toContainEqual(monitor);
	const added = updated.find((i) => i.label === 'USB-A · слева 2')!;
	expect(added.position!.offset).toBeGreaterThan(2000);
	expect(added.position!.offset).toBeLessThan(8000);
});

it('не ставит новое гнездо поверх соседнего разъёма другого типа', () => {
	const neighbor = {
		...hdmi,
		label: 'HDMI · справа',
		position: { side: 'right', offset: 10000 }
	} as const;
	const { updated } = arrangePorts(usb, [neighbor, usb], { right: 1 });
	expect(updated[0]).toEqual(neighbor);
	expect(updated[1]!.position!.offset).toBeLessThan(9000);
});

it('при наращивании ряда через счётчик все гнёзда различимы вплоть до лимита', () => {
	let draft = [usb];
	for (let n = 1; n <= 48; n++) draft = arrangePorts(draft[0]!, draft, { left: n }, [usb]).updated;
	const offsets = draft.map((i) => i.position!.offset);
	expect(new Set(offsets).size).toBe(48);
	expect(offsets).toEqual([...offsets].sort((a, b) => a - b));
	expect(offsets.at(-1)).toBeLessThan(10000);
});

it('смена поверхности с боковой на верхнюю не теряет ключ и не занимает место соседа', () => {
	const port = {
		...usb,
		label: 'USB-A · слева',
		position: { side: 'left', offset: 8200 }
	} satisfies ChecklistItem;
	const other = {
		...hdmi,
		label: 'HDMI · сверху',
		position: { side: 'top', offset: 5000 }
	} satisfies ChecklistItem;
	const next = changeSide([port, other], port.key, 'top');
	expect(next[0]).toMatchObject({
		key: usb.key,
		label: 'USB-A · сверху',
		position: { side: 'top' }
	});
	expect(next[0]?.position?.offset).not.toBe(5000);
	expect(next[1]).toEqual(other);
});
