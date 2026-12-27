// @vitest-environment node
import { expect, it } from 'vitest';
import type { ChecklistItem } from '$api/ChecklistItem';
import { Contour, clearance, layout } from './contour.js';

it('нумерует обе боковые стороны снизу вверх, обе горизонтальные слева направо', () => {
	for (const type of ['laptop', 'phone', 'tablet'] as const) {
		const rim = new Contour(type, 340);
		for (const side of ['left', 'right', 'back', 'front', 'top', 'bottom'] as const) {
			const first = rim.at({ side, offset: 2500 });
			if (
				['left', 'right', ...(type === 'laptop' ? ['back', 'front'] : ['top', 'bottom'])].includes(
					side
				)
			) {
				const last = rim.at({ side, offset: 7500 })!;
				expect(rim.position(first!)).toEqual({ side, offset: 2500 });
				const a = rim.point(first!),
					b = rim.point(last);
				if (side === 'left' || side === 'right') expect(a.y).toBeGreaterThan(b.y);
				else expect(a.x).toBeLessThan(b.x);
			} else expect(first).toBeUndefined();
		}
	}
});

it('проецирует жест на скругление и указывает сторону до и после поворота', () => {
	const rim = new Contour('speaker', 480);
	const d = rim.nearest(0, 0, 20);
	const { x, y, angle } = rim.point(d);
	expect(x).toBeCloseTo(19, 0);
	expect(y).toBeCloseTo(19, 0);
	expect(Math.sin(angle)).toBeCloseTo(-Math.SQRT1_2, 2);
	expect(rim.position(d - 2).side).toBe('left');
	expect(rim.position(d + 2).side).toBe('back');
});

it.each([1, -1])(
	'сначала подходит вплотную, затем перепрыгивает плотную группу в направлении %i',
	(sign) => {
		const rim = new Contour('speaker', 480);
		const other = [
			{ icon: 'jack', d: 200 },
			{ icon: 'usb-a', d: 236 }
		];
		const zones = rim.zones('usb-c', 40, other);
		const start = sign === 1 ? 161 : 278;
		const edge = rim.step(start, 16 * sign, zones);
		const end = rim.step(edge, 2 * sign, zones);
		for (const [d, near] of [
			[edge, sign === 1 ? other[0]! : other[1]!],
			[end, sign === 1 ? other[1]! : other[0]!]
		] as const) {
			const gap = clearance(rim.glyph('usb-c', d, 40), rim.glyph(near.icon, near.d, 40));
			expect(gap).toBeGreaterThanOrEqual(2);
			expect(gap).toBeLessThanOrEqual(3);
		}
		expect(sign * (end - edge)).toBeGreaterThan(95);
	}
);

it.each([1, -1])(
	'перескакивает через начало контура по дуге, не перекрывая гнездо (%i)',
	(sign) => {
		const rim = new Contour('speaker', 480);
		const zones = rim.zones('usb-c', 40, [{ icon: 'jack', d: 0 }]);
		let d = sign === 1 ? rim.length - 47 : 47;
		d = rim.step(d, sign * 16, zones);
		const next = rim.step(d, sign * 2, zones);
		expect(rim.position(d).side).toBe(sign === 1 ? 'left' : 'back');
		expect(rim.position(next).side).toBe(sign === 1 ? 'back' : 'left');
		for (const at of [d, next]) {
			const gap = clearance(rim.glyph('usb-c', at, 40), rim.glyph('jack', 0, 40));
			expect(gap).toBeGreaterThanOrEqual(2);
			expect(gap).toBeLessThanOrEqual(3);
		}
	}
);

it('сдвигает ровно на 2 и 16 экранных пикселей и выбирает ближайший видимый значок при пересечении целей касания', () => {
	const rim = new Contour('speaker', 480);
	expect(rim.step(185, 2, [])).toBe(187);
	expect(rim.step(185, -16, [])).toBe(169);
	const a = { d: 200, icon: 'usb-c' },
		b = { d: 234, icon: 'jack' };
	const { x, y } = rim.point(219);
	expect(rim.closest(x, y, 40, [b, a])).toBe(a);
});

it('плотная схема увеличивается, все точки остаются на своей стороне, а исходные координаты сохраняются', () => {
	const saved: ChecklistItem[] = Array.from({ length: 48 }, (_, i) => ({
		key: String(i),
		label: 'USB-C · слева ' + (i + 1),
		icon: 'usb-c',
		group: 'Разъёмы',
		position: { side: 'left', offset: (i + 1) * 200 }
	}));
	const items = structuredClone(saved);
	for (const width of [620, 260, 480]) {
		const { rim, size, pins } = layout('laptop', items, width, 1);
		expect(pins).toHaveLength(48);
		expect(rim.height).toBeGreaterThan(1000);
		expect(pins.every((p) => rim.position(p.d).side === 'left')).toBe(true);
		for (let i = 1; i < pins.length; i++) {
			const before = rim.glyph('usb-c', pins[i - 1]!.d, size);
			const after = rim.glyph('usb-c', pins[i]!.d, size);
			expect(clearance(before, after)).toBeGreaterThanOrEqual(2);
		}
	}
	expect(items).toEqual(saved);
});

it('четыре разъёма колонки помещаются на узком экране при увеличении 150%', () => {
	const ports: ChecklistItem[] = [
		{
			icon: 'usb-c',
			key: 'first',
			group: 'Разъёмы',
			label: 'USB-C · слева 1',
			position: { side: 'left', offset: 3000 }
		},
		{
			icon: 'usb-c',
			key: 'second',
			group: 'Разъёмы',
			label: 'USB-C · слева 2',
			position: { side: 'left', offset: 6600 }
		},
		{
			icon: 'jack',
			key: 'audio',
			group: 'Разъёмы',
			label: 'Аудио · сзади',
			position: { side: 'back', offset: 6400 }
		},
		{
			icon: 'dc',
			key: 'power',
			group: 'Разъёмы',
			label: 'Питание · справа',
			position: { side: 'right', offset: 5500 }
		}
	];
	const { rim, size } = layout('speaker', ports, 268, 1.5);
	expect(rim.width).toBeLessThanOrEqual(268);
	expect(size).toBeGreaterThanOrEqual(30);
});

it.each([238, 480])(
	'у двух старых USB-C на колонке первый шаг свободен при ширине корпуса %i',
	(width) => {
		const ports = [1, 2].map((n) => ({
			label: 'USB-C · слева ' + n,
			key: 'port-' + n,
			icon: 'usb-c',
			group: 'Разъёмы'
		}));
		const { rim, size, pins } = layout('speaker', ports, width, 1);
		expect(rim.width).toBe(width);
		const first = pins[0]!,
			second = pins[1]!;
		const zones = rim.zones(first.icon, size, [second]);
		const step = rim.step(first.d, 2, zones);
		expect(step - first.d).toBeCloseTo(2);
		expect(step).toBeLessThan(second.d);
		expect(second.d).toBeCloseTo(rim.at({ side: 'left', offset: 6667 })!);
	}
);

it.each(['laptop', 'phone', 'tablet', 'desktop', 'speaker'] as const)(
	'обычный контур %s в просмотре оставляет место для проверок без внутренней прокрутки',
	(outline) => {
		const ports = [1, 2].map((n) => ({
			label: 'USB-C · слева ' + n,
			key: 'port-' + n,
			icon: 'usb-c',
			group: 'Разъёмы'
		}));
		const { rim, size } = layout(outline, ports, 580, 1, true);
		expect(rim.height).toBeLessThanOrEqual(145);
		expect(size).toBeGreaterThanOrEqual(26);
	}
);

it.each(['magsafe', 'rca'])('видимый зазор у двух %s до и после перехода за соседа', (icon) => {
	const rim = new Contour('speaker', 480);
	const size = 40;
	const neighbor = { d: 200, icon };
	const zones = rim.zones(icon, size, [neighbor]);
	const near = rim.step(154, 16, zones);
	const far = rim.step(near, 2, zones);
	// Оба пути в ports.ts занимают по горизонтали от x=2 до x=22, обводка 1,8 в viewBox 24.
	// Сверяем границы рисунков независимо от расчётов glyph и clearance.
	const visibleWidth = ((22 - 2 + 1.8) * size) / 24;
	const center = rim.point(neighbor.d).x;
	for (const distance of [center - rim.point(near).x, rim.point(far).x - center]) {
		expect(distance - visibleWidth).toBeGreaterThanOrEqual(2);
		expect(distance - visibleWidth).toBeLessThanOrEqual(3);
	}
});
