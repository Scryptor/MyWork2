// @vitest-environment node
import { expect, it } from 'vitest';
import { seriesSegments, extent, elapsed, reading, nearest } from './chart.js';

const points = (...values: (number | null)[]) =>
	values.map((value, i) => ({ ms: 250 + 1000 * i, value }));

it('разрывает линию при пропуске, сохраняет сдвиг первых данных и одиночную точку', () => {
	const samples = points(null, 45, 46, null, null, 88, null);
	const segments = seriesSegments(samples, 7000, 1);
	expect(segments).toHaveLength(2);
	expect(segments).toEqual([[samples[1], samples[2]], [samples[5]]]);
	expect(seriesSegments(points(null, null), 2000, 320)).toEqual([]);
});

it('за четыре часа помещает каждую полную колонку в четыре точки, сохраняя краткий пик и провал в исходном порядке', () => {
	const samples = Array.from({ length: 14401 }, (_, i) => ({
		ms: 1000 * i,
		value: i === 99 ? 96 : i === 101 ? 21 : 40
	}));
	const line = seriesSegments(samples, 14400000, 120)[0]!;
	expect(line.length).toBeLessThanOrEqual(480);
	expect(line[0]).toEqual(samples[0]);
	expect(line.at(-1)).toEqual(samples.at(-1));
	expect(line.map((p) => p.value)).toEqual(expect.arrayContaining([96, 21]));
	expect(line.every((p, i) => !i || line[i - 1]!.ms < p.ms)).toBe(true);
});

it('совмещает время и диапазон разных по длительности замеров, обрабатывает постоянную величину, нули и пропуски', () => {
	const a = points(0, 0, null);
	const b = points(-2, 3, null, 100);
	const axes = extent([
		{ points: a, duration: 2600 },
		{ points: b, duration: 4260 }
	]);
	expect(axes.duration).toBe(4260);
	expect(axes.low).toBeLessThanOrEqual(-2);
	expect(axes.high).toBeGreaterThanOrEqual(100);
	const flat = extent([{ points: a, duration: 2250 }]);
	expect(flat.low).toBeLessThan(0);
	expect(flat.high).toBeGreaterThan(0);
	expect(extent([{ points: points(null), duration: 0 }]).duration).toBeGreaterThanOrEqual(250);
});

it('в точке пропуска не подменяет значение соседним, после остановки нет показаний', () => {
	const samples = points(40, null, 58);
	expect(nearest(samples, 1251)).toEqual(samples[1]);
	expect(nearest(samples, 2249)).toEqual(samples[2]);
	expect(nearest(samples, 3000)).toBeNull();
	expect(nearest(samples, 0)).toBeNull();
	expect(nearest([], 0)).toBeNull();
});

it('различает ноль и отсутствие данных, не скрывает дробь в исходных значениях', () => {
	expect(reading(-22, '°C', true)).toBe('−22 °C');
	expect(reading(0, '°C', true)).toBe('0 °C');
	expect(reading(1.25, '%', true)).toBe('+1,25 %');
	expect(reading(null, '°C')).toBe('—');
	expect(reading(40.00112233, '°C', false, true)).toBe('40,00112233 °C');
	expect(reading(0.0001, 'В', true)).not.toContain('0 В');
	expect(elapsed(14400500)).toBe('4:00:00,500');
	expect(elapsed(0)).toBe('00:00');
});

it.each([
	[8_000_000_000, 8_010_000_000],
	[8_000_000_000, 8_000_000_058],
	[1.2, 1.201],
	[0.00000004, 0.000000045],
	[-0.00121, -0.00119],
	[19.8, 24.7],
	[-1, 1]
])('подписи шкалы от %s до %s различимы и соответствуют делениям', (low, high) => {
	const { labels, ticks } = extent([{ points: points(low, high), duration: 2000 }]);
	expect(new Set(ticks).size).toBe(labels.length);
	ticks.forEach((text, i) => {
		const numeric = Number(text.replace(',', '.').replace('−', '-'));
		const magnitude = Math.abs(labels[i]!) || 1;
		expect(Math.abs(numeric - labels[i]!) / magnitude).toBeLessThan(1e-14);
	});
});

it('шкала температур охватывает пики и имеет округлённые деления с равным шагом', () => {
	const axes = extent([{ points: points(38.9, 96, 74), duration: 3000 }]);
	expect(axes.low).toBeLessThan(38.9);
	expect(axes.high).toBeGreaterThan(96);
	expect(Number.isInteger(axes.low) && Number.isInteger(axes.high)).toBe(true);
	expect(axes.labels[0]).toBe(axes.high);
	expect(axes.labels.at(-1)).toBe(axes.low);
	expect(axes.labels.length).toBeLessThanOrEqual(7);
	expect(axes.labels.every((n, i) => i === 0 || axes.labels[i - 1]! - n === 20)).toBe(true);
});
