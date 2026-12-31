import { describe, it, expect } from 'vitest';
import { sizes, sizesFor, newRoll, pitch, rollDetails, rollTitle } from './rolls.js';

describe('Рулоны для шаблонов', () => {
	it('в каталоге есть маленькие, складские и почтовые этикетки без повторов и неподдерживаемых размеров', () => {
		const ids = sizes.map(([w, h]) => w + 'x' + h);
		expect(ids).toEqual(
			expect.arrayContaining([
				'10x5',
				'15x10',
				'20x15',
				'25x20',
				'30x20',
				'40x30',
				'43x15',
				'43x25',
				'50x70',
				'58x30',
				'58x40',
				'58x60',
				'75x120',
				'80x100',
				'100x50',
				'100x70',
				'100x72',
				'100x150',
				'102x152',
				'105x148'
			])
		);
		expect(new Set(ids).size).toBe(ids.length);
		for (const [w, h] of sizes) {
			expect(w >= 5 && w <= 105.7 && h >= 5 && h <= 200, w + '×' + h).toBe(true);
		}
	});
	it.each(['58 × 40 мм', '58х40', '58X40', '58 x 40', '58*40', ' 58  40 ', '58Х40'])(
		'распознаёт %s и не меняет оси',
		(q) => {
			expect(sizesFor(q)).toEqual([[58, 40]]);
		}
	);
	it('фильтрует по ширине, в том числе при незавершённом вводе пары', () => {
		expect(sizesFor('58')).toContainEqual([58, 60]);
		expect(sizesFor('58×')).toEqual(sizesFor('58'));
		expect(sizesFor('58').every(([width]) => width === 58)).toBe(true);
		expect(sizesFor('100х1')).toContainEqual([100, 150]);
		expect(sizesFor('58x40x2')).toEqual([]);
		expect(sizesFor('')).toHaveLength(sizes.length);
	});
	it('выбирает зазор независимо от формата и не переносит настройки чужого рулона', () => {
		const p = newRoll(58, 40, 3, 'D', 300)!;
		expect(p).toMatchObject({
			width_mm: 58,
			height_mm: 40,
			window_mm: 58,
			q_length: 40,
			q_gap: 3,
			mode: 'D',
			dpi: 300,
			x_shift: 0,
			y_shift: 0,
			calibrated: '',
			speed: null,
			darkness: null,
			notes: ''
		});
		expect(rollDetails(p)).toBe('58 × 40 мм · зазор 3 мм');
		expect(rollDetails(p, true)).toBe('58 × 40 мм · 300 dpi');
		expect(pitch(p)).toBe(43);
		const title = '58 × 40 мм · термо · зазор 3 мм';
		expect(rollTitle(p)).toBe(title);
		expect(rollTitle({ ...p, name: title })).toBe(title);
		const q = newRoll(58, 40, 2, 'D', 300)!;
		expect(pitch(q)).toBe(42);
		expect(q.id).not.toBe(p.id);
		const continuous = newRoll(53.5, 21.4, 0, 'T', 203)!;
		expect(continuous).toMatchObject({
			window_mm: 54,
			q_length: 21,
			q_gap: 0,
			dpi: 203,
			mode: 'T'
		});
		expect(pitch(continuous)).toBe(21.4);
		expect(rollDetails(continuous)).toContain('без зазора');
	});
	it.each([
		[106, 30, 2],
		[5, 201, 2],
		[30, 20, -1],
		[15, 12, 2.5],
		[43, 15, 31],
		[NaN, 10, 0],
		[10, NaN, 1],
		[10, 7, NaN]
	])('отклоняет неподдерживаемый рулон %s × %s с зазором %s', (w, h, g) => {
		expect(newRoll(w, h, g, 'D', 300)).toBeNull();
	});
});
