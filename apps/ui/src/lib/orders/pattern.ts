/** Точки нумеруются по строкам слева направо. Старые ключи 3×3 остаются строками «1596». */
export const PATTERN_MIN_POINTS = 4;
export const PATTERN_SIZES = [3, 4, 5] as const;
export type PatternSize = (typeof PATTERN_SIZES)[number];

export function patternSize(value: string): PatternSize {
	if (value.startsWith('4:')) return 4;
	if (value.startsWith('5:')) return 5;
	return 3;
}

export const gridLabel = (size: PatternSize) => `${size}×${size}`;

/** Читает и незавершённый рисунок. Двузначные номера остаются целыми. */
export function patternPoints(value: string): number[] {
	return (patternSize(value) === 3 ? [...value] : value.slice(2).split(',')).map(Number);
}

function encode(points: number[], size: PatternSize): string {
	if (points.length === 0) return '';
	return size === 3 ? points.join('') : `${size}:${points.join(',')}`;
}

const isPoint = (p: number, size: PatternSize) => Number.isInteger(p) && p >= 1 && p <= size * size;

/** На прямом отрезке добавляем все ещё не выбранные точки в направлении движения. */
export function addPoint(value: string, point: number, size = patternSize(value)): string {
	const points = patternPoints(value);
	if (!isPoint(point, size) || points.includes(point)) return value;
	const last = points.at(-1);
	if (last !== undefined) {
		const row = Math.floor((last - 1) / size);
		const col = (last - 1) % size;
		const dr = Math.floor((point - 1) / size) - row;
		const dc = ((point - 1) % size) - col;
		const steps = Math.max(Math.abs(dr), Math.abs(dc));
		for (let i = 1; i < steps; i++) {
			const r = row + (dr * i) / steps;
			const c = col + (dc * i) / steps;
			if (!Number.isInteger(r) || !Number.isInteger(c)) continue;
			const mid = r * size + c + 1;
			if (!points.includes(mid)) points.push(mid);
		}
	}
	points.push(point);
	return encode(points, size);
}

export function undoPoint(value: string): string {
	return encode(patternPoints(value).slice(0, -1), patternSize(value));
}

export function patternText(value: string): string {
	const size = patternSize(value);
	const text = patternPoints(value).join(' · ');
	return size === 3 ? text : `${gridLabel(size)} · ${text}`;
}

/** Те же ограничения и однозначная запись, что в mw_domain::pattern. */
export function patternReady(value: string): boolean {
	const size = patternSize(value);
	const points = patternPoints(value);
	return (
		points.length >= PATTERN_MIN_POINTS &&
		points.length <= size * size &&
		points.every((p) => isPoint(p, size)) &&
		new Set(points).size === points.length &&
		encode(points, size) === value
	);
}

export function isPattern(value: string): boolean {
	return value === '' || patternReady(value);
}
