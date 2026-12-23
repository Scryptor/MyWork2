import type { DiagnosticPoint } from '$api/DiagnosticPoint';

export type Sample = { ms: number; value: number };

export function elapsed(ms: number): string {
	const seconds = Math.floor(ms / 1000);
	const hours = Math.floor(seconds / 3600);
	const pad = (n: number) => String(n).padStart(2, '0');
	return (
		(hours ? hours + ':' : '') +
		pad(Math.floor(seconds / 60) % 60) +
		':' +
		pad(seconds % 60) +
		(ms % 1000 ? ',' + String(ms % 1000).padStart(3, '0') : '')
	);
}

const short = new Intl.NumberFormat('ru-RU', { maximumFractionDigits: 2 });
export function reading(
	value: number | null,
	unit: string,
	delta = false,
	precise = false
): string {
	if (value === null) return '—';
	const magnitude = Math.abs(value);
	const number =
		precise || magnitude < 0.01 ? String(magnitude).replace('.', ',') : short.format(magnitude);
	const sign = value < 0 ? '−' : delta && value > 0 ? '+' : '';
	return sign + number + (unit ? ' ' + unit : '');
}

export function extent(traces: { points: DiagnosticPoint[]; duration: number }[]) {
	let low = Infinity,
		high = -Infinity,
		duration = 1;
	for (const { points, duration: total } of traces) {
		duration = Math.max(duration, total, points.at(-1)?.ms ?? 0);
		for (const { value } of points)
			if (value !== null) {
				low = Math.min(low, value);
				high = Math.max(high, value);
			}
	}
	if (!Number.isFinite(low)) return { low: 0, high: 1, duration };
	const pad = (high - low) * 0.1 || Math.max(Math.abs(high) * 0.05, 1);
	return { low: low - pad, high: high + pad, duration };
}

/** Для одной экранной колонки оставляем края и оба экстремума в порядке
 * замера. Пропущенный отсчёт всегда начинает новый отрезок, даже в одной
 * колонке. Таблица и курсор работают с несокращёнными данными. */
export function seriesSegments(
	points: DiagnosticPoint[],
	duration: number,
	width: number
): Sample[][] {
	const columns = Math.max(1, Math.floor(width));
	const result: Sample[][] = [];
	let line: Sample[] = [];
	let column = -1;
	let first: Sample, last: Sample, min: Sample, max: Sample;
	function emit() {
		if (column < 0) return;
		const middle = min.ms < max.ms ? [min, max] : [max, min];
		line.push(first);
		for (const p of middle) if (p.ms > line.at(-1)!.ms && p.ms < last.ms) line.push(p);
		if (last.ms > first.ms) line.push(last);
		column = -1;
	}
	for (const { ms, value } of points) {
		if (value === null) {
			emit();
			if (line.length) result.push(line);
			line = [];
			continue;
		}
		const bucket = Math.min(columns - 1, Math.floor((ms / Math.max(duration, 1)) * columns));
		const point = { ms, value };
		if (bucket !== column) {
			emit();
			column = bucket;
			first = last = min = max = point;
		} else {
			if (value < min!.value) min = point;
			if (value > max!.value) max = point;
			last = point;
		}
	}
	emit();
	if (line.length) result.push(line);
	return result;
}

/** Поиск по реальным меткам времени, без продолжения линии за её пределы. */
export function nearest(points: DiagnosticPoint[], ms: number): DiagnosticPoint | null {
	if (!points.length || ms < points[0]!.ms || ms > points.at(-1)!.ms) return null;
	let left = 0,
		right = points.length - 1;
	while (left < right) {
		const mid = (left + right) >>> 1;
		if (points[mid]!.ms < ms) left = mid + 1;
		else right = mid;
	}
	const next = points[left]!,
		previous = points[left - 1];
	return previous && ms - previous.ms <= next.ms - ms ? previous : next;
}
