import { expect, it } from 'vitest';
import type { ChecklistItem } from '$api/ChecklistItem';
import { arrangePorts, isPort, samePortPosition, portCounts } from './positions.js';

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
