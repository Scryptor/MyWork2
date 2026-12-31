/** Единицы документа — миллиметры. Индексы выделения textarea — UTF-16. */
export interface Run {
	text: string;
	font?: string;
	size?: number;
	bold?: boolean;
	italic?: boolean;
	underline?: boolean;
}
export interface Box {
	x: number;
	y: number;
	w: number;
	h: number;
	ratio?: number | null;
}
export const kindNames = {
	text: 'Текст',
	icon: 'Значок',
	image: 'Изображение',
	code: 'Код',
	line: 'Линия',
	rect: 'Прямоугольник',
	ellipse: 'Эллипс',
	diamond: 'Ромб',
	frame: 'Рамка',
	divider: 'Разделитель',
	tree: 'Дерево'
} as const;
export type Kind = keyof typeof kindNames;
export interface Layer extends Box {
	kind: Kind;
	hidden?: boolean;
	runs?: Run[];
	align?: string;
	line?: number;
	auto?: boolean;
	stroke?: number;
	filled?: boolean;
	src?: string;
	name?: string;
	flip?: boolean;
	turn?: number;
	threshold?: number;
	dither?: boolean;
	transparent?: boolean;
	invert?: boolean;
	icon?: string;
	code?: string;
	qr_icon?: string;
	data?: string;
}
export interface Layout {
	width: number;
	height: number;
	layers: Layer[];
}
export type Paper = Pick<Layout, 'width' | 'height'>;
export const blank = (width: number, height: number): Layout => ({ width, height, layers: [] });
export function makeLayer(kind: Kind, { width: w, height: h }: Paper): Layer {
	const layer: Layer = { kind, x: w * 0.15, y: h * 0.25, w: w * 0.7, h: h * 0.5 };
	if (kind === 'text')
		return {
			...layer,
			runs: [{ text: 'Надпись', font: 'golos', size: 14 }],
			auto: true,
			align: 'center'
		};
	if (kind === 'line' || kind === 'divider')
		return { ...layer, h: kind === 'line' ? 0.3 : 2, y: h / 2 };
	if (kind === 'frame') return { kind, x: 1, y: 1, w: w - 2, h: h - 2 };
	if (kind === 'code')
		return {
			...layer,
			code: 'qr',
			data: 'PCB-B-0042',
			x: w * 0.05,
			y: h * 0.05,
			w: w * 0.9,
			h: h * 0.9
		};
	if (kind === 'icon') return { ...layer, icon: 'fx:el_ic' };
	return layer;
}
export function layerTitle(l: Layer) {
	return l.kind === 'text'
		? textOf(l.runs ?? [])
				.trim()
				.split('\n')[0] || kindNames.text
		: l.kind === 'code'
			? l.data || kindNames.code
			: kindNames[l.kind];
}
export const textOf = (runs: Run[]) => runs.map((r) => r.text).join('');
export function runAt(runs: Run[], at: number): Run {
	for (const run of runs) {
		if (at < run.text.length) return run;
		at -= run.text.length;
	}
	return runs.at(-1) ?? { text: '' };
}
function merge(runs: Run[], fallback: Run): Run[] {
	const result: Run[] = [];
	for (const run of runs) {
		if (!run.text) continue;
		const prev = result.at(-1);
		if (
			prev &&
			(prev.font ?? 'sans') === (run.font ?? 'sans') &&
			(prev.size ?? 9) === (run.size ?? 9) &&
			!!prev.bold === !!run.bold &&
			!!prev.italic === !!run.italic &&
			!!prev.underline === !!run.underline
		)
			prev.text += run.text;
		else result.push({ ...run });
	}
	return result.length ? result : [{ ...fallback, text: '' }];
}
function segment(
	runs: Run[],
	start: number,
	end: number,
	style: Partial<Omit<Run, 'text'>> = {}
): Run[] {
	const out: Run[] = [];
	let i = 0;
	for (const run of runs) {
		const left = Math.max(start - i, 0),
			right = Math.min(end - i, run.text.length);
		if (right > left) out.push({ ...run, ...style, text: run.text.slice(left, right) });
		i += run.text.length;
	}
	return out;
}
const low = (text: string, index: number) =>
	index > 0 && text.charCodeAt(index) >= 0xdc00 && text.charCodeAt(index) <= 0xdfff;
export function formatRuns(
	runs: Run[],
	start: number,
	end: number,
	style: Partial<Omit<Run, 'text'>>
) {
	const text = textOf(runs);
	if (start === end) {
		start = 0;
		end = text.length;
	}
	if (low(text, start)) start--;
	if (low(text, end)) end++;
	return merge(
		[
			...segment(runs, 0, start),
			...segment(runs, start, end, style),
			...segment(runs, end, text.length)
		],
		{ ...runAt(runs, 0), ...style }
	);
}
/** Сохраняем каждый незатронутый фрагмент при вставке, замене и удалении в середине надписи. */
export function editText(runs: Run[], text: string) {
	const old = textOf(runs);
	let start = 0,
		back = 0;
	while (start < text.length && old[start] === text[start]) start++;
	if (low(old, start) || low(text, start)) start--;
	while (
		back < Math.min(old.length, text.length) - start &&
		old[old.length - 1 - back] === text[text.length - 1 - back]
	)
		back++;
	if (low(old, old.length - back) || low(text, text.length - back)) back--;
	const style = runAt(runs, start === old.length ? Math.max(0, start - 1) : start);
	return merge(
		[
			...segment(runs, 0, start),
			{ ...style, text: text.slice(start, text.length - back) },
			...segment(runs, old.length - back, old.length)
		],
		runAt(runs, 0)
	);
}

const round = (x: number) => Math.round(x * 1000) / 1000;
const clamp = (v: number, min: number, max: number) => Math.min(max, Math.max(min, v));
export function moveBox(p: Paper, b: Box, dx: number, dy: number, snap: boolean) {
	function move(pos: number, d: number, max: number) {
		const v = clamp(round(pos + d), 0, max);
		return snap && Math.abs(v - max / 2) < 0.55 ? max / 2 : v;
	}
	return { x: move(b.x, dx, p.width - b.w), y: move(b.y, dy, p.height - b.h) };
}
export const handles = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'] as const;
export type Handle = (typeof handles)[number];
export function changeBox(p: Paper, b: Box, handle: Handle, dx: number, dy: number): Box {
	const west = handle.includes('w'),
		north = handle.includes('n');
	const horizontal = west || handle.includes('e'),
		vertical = north || handle.includes('s');
	const maxW = west ? b.x + b.w : p.width - b.x,
		maxH = north ? b.y + b.h : p.height - b.y;
	let w = horizontal ? clamp(round(b.w + dx * (west ? -1 : 1)), 0.1, maxW) : b.w;
	let h = vertical ? clamp(round(b.h + dy * (north ? -1 : 1)), 0.1, maxH) : b.h;
	if (b.ratio) {
		const target =
			horizontal && (!vertical || Math.abs(dx) > Math.abs(dy) * b.ratio) ? w : h * b.ratio;
		w = clamp(target, Math.max(0.1, b.ratio * 0.1), Math.min(maxW, maxH * b.ratio));
		h = w / b.ratio;
	}
	return {
		x: west ? Math.max(0, b.x + b.w - w) : b.x,
		y: north ? Math.max(0, b.y + b.h - h) : b.y,
		w,
		h
	};
}
function scaled(base: Layout, paper: Paper): Layout {
	const sx = paper.width / base.width,
		sy = paper.height / base.height;
	if (sx === 1 && sy === 1) return base;
	return {
		...paper,
		layers: base.layers.map((l) => {
			let w = l.w * sx,
				h = l.h * sy;
			if (l.ratio) {
				w = Math.min(w, h * l.ratio);
				h = w / l.ratio;
			}
			return { ...l, x: l.x * sx, y: l.y * sy, w, h };
		})
	};
}

interface Snapshot {
	value: Layout;
	selected: number;
	base: Layout;
}
/** Неизменяемые снимки разделяют неизменённые слои и исходник для повторного поворота. */
export class EditorHistory {
	#past: Snapshot[] = [];
	#future: Snapshot[] = [];
	#now: Snapshot;
	#last?: { field: string; time: number; index: number };
	#drag?: Snapshot;
	constructor(value: Layout) {
		this.#now = { value, base: value, selected: value.layers.length ? 0 : -1 };
	}
	get value() {
		return this.#now.value;
	}
	get selected() {
		return this.#now.selected;
	}
	get current() {
		return this.value.layers[this.selected];
	}
	get canUndo() {
		return this.#past.length > 0;
	}
	get canRedo() {
		return this.#future.length > 0;
	}
	select(i: number) {
		this.#now = { ...this.#now, selected: i };
		this.#last = undefined;
	}
	#record(old: Snapshot) {
		this.#past.push(old);
		if (this.#past.length > 80) this.#past.shift();
		this.#future = [];
	}
	#replace(layers: Layer[], selected: number, field?: string, time = performance.now()) {
		const value = { ...this.value, layers };
		if (
			!field ||
			!this.#last ||
			this.#last.field !== field ||
			this.#last.index !== selected ||
			time - this.#last.time > 700
		)
			this.#record(this.#now);
		this.#now = { value, base: value, selected };
		this.#last = field ? { field, time, index: selected } : undefined;
	}
	update(patch: Partial<Layer>, field?: string, time?: number) {
		if (!this.current) return;
		const layers = [...this.value.layers];
		const updated = { ...this.current, ...patch };
		if (updated.code && updated.code !== 'qr') delete updated.qr_icon;
		layers[this.selected] = updated;
		this.#replace(layers, this.selected, field, time);
	}
	add(layer: Layer) {
		if (this.value.layers.length >= 100) return;
		this.#replace([layer, ...this.value.layers], 0);
	}
	duplicate() {
		if (!this.current) return;
		this.add({ ...this.current, ...moveBox(this.value, this.current, 1, 1, false) });
	}
	remove() {
		if (!this.current) return;
		const layers = this.value.layers.filter((_, i) => i !== this.selected);
		this.#replace(layers, Math.min(this.selected, layers.length - 1));
	}
	move(step: number) {
		const at = this.selected + step;
		if (!this.current || at < 0 || at >= this.value.layers.length) return;
		const layers = [...this.value.layers];
		layers.splice(this.selected, 1);
		layers.splice(at, 0, this.current);
		this.#replace(layers, at);
	}
	resize(p: Paper) {
		this.#record(this.#now);
		this.#last = undefined;
		this.#now = {
			...this.#now,
			value: scaled(this.#now.base, { width: p.width, height: p.height })
		};
	}
	turn() {
		this.resize({ width: this.value.height, height: this.value.width });
	}
	dragStart() {
		this.#drag = this.#now;
		this.#last = undefined;
	}
	drag(patch: Partial<Box>) {
		if (!this.#drag || !this.current) return;
		const layers = [...this.#drag.value.layers];
		layers[this.selected] = { ...layers[this.selected]!, ...patch };
		const value = { ...this.value, layers };
		this.#now = { ...this.#now, value, base: value };
	}
	dragEnd(cancel = false) {
		if (this.#drag) {
			if (cancel) this.#now = this.#drag;
			else if (this.#drag.value !== this.value) this.#record(this.#drag);
		}
		this.#drag = undefined;
	}
	undo() {
		const prev = this.#past.pop();
		if (prev) {
			this.#future.push(this.#now);
			this.#now = prev;
		}
		this.#last = undefined;
	}
	redo() {
		const next = this.#future.pop();
		if (next) {
			this.#past.push(this.#now);
			this.#now = next;
		}
		this.#last = undefined;
	}
}
