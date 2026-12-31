import type { LabelMode } from '$api/LabelMode';
import type { LabelProfile } from '$api/LabelProfile';
import { normalizeSearch } from '#lib/format/search.js';
import { formatMm } from '#lib/print/settings.svelte.js';

/** Ширина поперёк ленты → высоты по ходу подачи. Источники в docs/thermal-labels.md.
 * Зазор зависит от вырубки, поэтому не входит в размер. */
const heights: Record<number, number[]> = {
	5: [10, 25],
	7: [19],
	8: [10, 30, 31],
	9: [6, 13, 32],
	10: [5, 10, 15, 20, 30, 37, 60, 90],
	11: [11],
	12: [7, 8, 10, 12, 40, 50],
	13: [13],
	14: [11, 14],
	15: [10, 15, 20, 21, 30, 40, 60],
	16: [10, 16],
	17: [17],
	18: [10, 12, 18],
	19: [19],
	20: [10, 15, 20, 30],
	22: [12],
	24: [14],
	25: [9, 10, 15, 20, 25, 32, 40, 43, 50, 70],
	27: [13],
	28: [75],
	29: [20, 29],
	30: [10, 12, 15, 20, 24, 25, 30, 40, 48, 50, 60, 73, 75, 78, 80, 98, 100, 148, 150],
	32: [10, 12, 19, 20, 24, 25, 32, 40, 48, 50, 60, 73, 75, 78, 98, 148, 150],
	35: [15, 20, 25],
	37: [23, 25, 37],
	38: [19, 23, 25],
	40: [
		10, 12, 15, 20, 24, 25, 30, 35, 40, 48, 50, 60, 70, 72, 73, 75, 78, 80, 98, 100, 107, 148, 150
	],
	42: [35],
	43: [10, 12, 15, 20, 24, 25, 30, 36, 43, 48, 50, 60, 73, 75, 78, 98, 148, 150],
	44: [40],
	45: [25, 30, 45, 125],
	46: [46],
	47: [25, 102],
	48: [40, 48],
	50: [
		10, 12, 15, 20, 24, 25, 30, 35, 40, 48, 50, 53, 60, 70, 73, 75, 78, 80, 98, 100, 108, 120, 148,
		150
	],
	52: [29, 30],
	53: [35],
	54: [25],
	55: [25, 70, 110, 125],
	56: [10, 12, 20, 24, 25, 56, 60, 73, 75, 78, 98, 148, 156],
	57: [30, 40, 60],
	58: [
		10, 12, 15, 20, 24, 25, 30, 35, 40, 48, 50, 58, 60, 62, 73, 75, 78, 80, 90, 98, 100, 120, 148,
		158
	],
	60: [20, 25, 30, 40, 50, 60, 67, 80, 100],
	63: [38],
	64: [45],
	65: [20, 38, 40],
	68: [68],
	70: [20, 21, 25, 30, 32, 35, 37, 40, 42, 48, 50, 70, 80, 100, 109, 120, 162],
	72: [15, 72, 100],
	74: [45],
	75: [10, 12, 20, 24, 25, 45, 48, 50, 53, 55, 60, 72, 73, 75, 78, 98, 100, 120, 148, 163, 175],
	76: [25, 50, 76, 120],
	79: [19],
	80: [24, 30, 40, 50, 60, 80, 100, 105, 120, 125, 150],
	84: [45],
	85: [63, 86, 124, 146],
	86: [86],
	90: [15, 40, 45, 50, 62, 90],
	92: [125],
	95: [10, 12, 20, 24, 25, 48, 60, 73, 78, 95, 97, 98, 148, 195],
	100: [
		10, 12, 20, 24, 25, 30, 34, 35, 40, 45, 48, 50, 53, 58, 60, 70, 72, 73, 75, 78, 80, 98, 100,
		102, 105, 120, 130, 146, 148, 150, 160, 180, 200
	],
	101: [10, 12, 20, 24, 25, 48, 60, 73, 78, 98, 101, 148],
	102: [45, 50, 53, 76, 102, 150, 152],
	104: [150],
	105: [74, 80, 148, 151]
};
export type Size = readonly [number, number];
export const sizes: Size[] = Object.entries(heights).flatMap(([w, list]) =>
	list.map((h) => [Number(w), h] as const)
);
export const frequent: Size[] = [
	[30, 20],
	[40, 30],
	[43, 15],
	[43, 25],
	[50, 30],
	[58, 30],
	[58, 40],
	[58, 60],
	[75, 120],
	[100, 50],
	[100, 100],
	[100, 150]
];

export function sizesFor(query: string): Size[] {
	const text = normalizeSearch(query)
		.replaceAll('мм', '')
		.trim()
		.replace(/ *[xх×*] */g, 'x')
		.replace(' ', 'x');
	if (!text) return sizes;
	const match = /^(\d+)(?:x(\d*))?$/.exec(text);
	if (!match) return [];
	const [, width, height] = match;
	return sizes.filter(([w, h]) =>
		height === undefined
			? String(w).startsWith(width!)
			: String(w) === width && String(h).startsWith(height)
	);
}
export const modes = [
	{ value: 'D' as const, label: 'Прямая термопечать' },
	{ value: 'T' as const, label: 'С риббоном' }
];
export function sizeText(width: number, height: number) {
	return formatMm(width) + ' × ' + formatMm(height) + ' мм';
}
const spacing = (p: LabelProfile) =>
	p.q_gap ? 'зазор ' + formatMm(p.q_gap) + ' мм' : 'без зазора';
export function mediumName(width: number, height: number, mode: LabelMode) {
	return sizeText(width, height) + ' · ' + (mode === 'D' ? 'термо' : 'риббон');
}
export function profileName(p: LabelProfile) {
	return mediumName(p.width_mm, p.height_mm, p.mode) + ' · ' + spacing(p);
}
export function rollDetails(p: LabelProfile, system = false) {
	return sizeText(p.width_mm, p.height_mm) + ' · ' + (system ? p.dpi + ' dpi' : spacing(p));
}
export function rollTitle(p: LabelProfile) {
	const dimensions = sizeText(p.width_mm, p.height_mm);
	if (!p.name.includes(dimensions)) return p.name + ' · ' + rollDetails(p);
	const suffix = ' · ' + spacing(p);
	return p.name.endsWith(suffix) ? p.name : p.name + suffix;
}
export const pitch = (p: LabelProfile) => Math.round((p.height_mm + p.q_gap) * 1000) / 1000;

/** Новый размер не должен унаследовать сдвиг, окно и калибровку другого носителя. */
export function newRoll(
	width: number,
	height: number,
	gap: number,
	mode: LabelMode,
	dpi: number
): LabelProfile | null {
	if (!(
		width >= 5 &&
		width <= 105.7 &&
		height >= 5 &&
		height <= 200 &&
		Number.isInteger(gap) &&
		gap >= 0 &&
		gap <= 30
	))
		return null;
	return {
		id: 'roll-' + width + 'x' + height + '-' + gap + '-' + mode + '-' + dpi,
		name: mediumName(width, height, mode),
		width_mm: width,
		height_mm: height,
		q_length: Math.round(height),
		q_gap: gap,
		window_mm: Math.ceil(width),
		x_shift: 0,
		y_shift: 0,
		dpi,
		mode,
		darkness: null,
		speed: null,
		notes: '',
		calibrated: ''
	};
}
