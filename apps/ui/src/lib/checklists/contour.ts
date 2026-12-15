import type { ChecklistItem } from '$api/ChecklistItem';
import type { ChecklistOutline } from '$api/ChecklistOutline';
import type { ChecklistPosition } from '$api/ChecklistPosition';
import { portPositions, type Side } from './positions.js';

// Координаты рисунка. И контур, и маркеры масштабируются из одной системы отсчёта.
export const shapes = {
	phone: [174, 344, 30],
	laptop: [420, 254, 19],
	tablet: [244, 326, 23],
	console: [354, 294, 34],
	desktop: [176, 326, 23],
	display: [430, 232, 13],
	watch: [230, 254, 60],
	headphones: [320, 252, 85],
	speaker: [480, 200, 65],
	camera: [360, 230, 30],
	universal: [390, 224, 28]
} satisfies Record<ChecklistOutline, [number, number, number]>;

type Pin = { icon: string; d: number };
type Point = { x: number; y: number };
type Zone = { from: number; to: number };
type Glyph = ReturnType<Contour['glyph']>;
const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(v, hi));
const quarter = Math.PI / 2;
const gap = 2.5;

// Габариты путей ports.ts без обводки, в единицах viewBox. Для круглых гнёзд уменьшаем сам рисунок.
const bounds: Record<string, [number, number, number?]> = {
	'custom-port': [18, 14],
	'usb-a': [20, 11],
	'usb-c': [20, 10, 5],
	'micro-usb': [20, 8],
	'mini-usb': [18, 12],
	'usb-b': [16, 16],
	lightning: [20, 8, 4],
	thunderbolt: [20, 18],
	hdmi: [20, 12],
	'mini-hdmi': [18, 10],
	'micro-hdmi': [18, 10],
	displayport: [20, 12],
	'mini-dp': [14, 14],
	vga: [20, 10],
	dvi: [20, 12],
	rj45: [18, 15],
	jack: [16, 16, 8],
	rca: [20, 9, 4.5],
	toslink: [16, 16],
	antenna: [20, 20, 10],
	sd: [14, 20],
	microsd: [12, 20],
	sim: [16, 18],
	dc: [18, 18, 9],
	magsafe: [20, 12, 2],
	pogo: [20, 4, 2],
	iec: [18, 16],
	sata: [20, 10],
	m2: [20, 10]
};

function edgeDistance(pt: Point, g: Glyph) {
	const x = pt.x - g.x,
		y = pt.y - g.y;
	return (
		Math.hypot(
			Math.max(0, Math.abs(x * g.c + y * g.s) - g.a),
			Math.max(0, Math.abs(y * g.c - x * g.s) - g.b)
		) - g.r
	);
}

export function clearance(p: Glyph, q: Glyph) {
	let distance = Infinity;
	for (const a of p.corners) distance = Math.min(distance, edgeDistance(a, q) - p.r);
	for (const b of q.corners) distance = Math.min(distance, edgeDistance(b, p) - q.r);
	return distance;
}

// Расстояние d идёт по часовой стрелке в экранных пикселях от середины левого верхнего скругления.
export class Contour {
	readonly width: number;
	readonly height: number;
	readonly radius: number;
	readonly length: number;
	readonly edges: Side[];
	private readonly arc: number;
	private readonly horizontal: number;
	private readonly vertical: number;

	constructor(outline: ChecklistOutline, width: number) {
		const [w, h, r] = shapes[outline];
		this.width = width;
		this.height = (h * width) / w;
		this.radius = (r * width) / w;
		this.arc = this.radius * quarter;
		this.horizontal = width - 2 * this.radius + this.arc;
		this.vertical = this.height - 2 * this.radius + this.arc;
		this.length = 2 * (this.horizontal + this.vertical);
		this.edges =
			outline === 'phone' || outline === 'tablet'
				? ['top', 'right', 'bottom', 'left']
				: ['back', 'right', 'front', 'left'];
	}

	private wrap(d: number) {
		return d >= 0 && d < this.length ? d : ((d % this.length) + this.length) % this.length;
	}

	private start(index: number) {
		return (
			Math.floor(index / 2) * (this.horizontal + this.vertical) + (index % 2) * this.horizontal
		);
	}

	at({ side, offset }: ChecklistPosition) {
		const index = this.edges.indexOf(side);
		if (index < 0) return;
		const fraction = (index === 1 || index === 2 ? 10000 - offset : offset) / 10000;
		return this.start(index) + fraction * (index % 2 ? this.vertical : this.horizontal);
	}

	position(d: number): ChecklistPosition {
		d = this.wrap(d);
		const index = this.edges.findLastIndex((_, i) => this.start(i) <= d);
		const value = Math.round(
			((d - this.start(index)) / (index % 2 ? this.vertical : this.horizontal)) * 10000
		);
		return { side: this.edges[index]!, offset: index === 1 || index === 2 ? 10000 - value : value };
	}

	point(d: number) {
		const { width: w, height: h, radius: r, arc } = this;
		const horizontal = this.horizontal - arc,
			vertical = this.vertical - arc;
		const curve = (cx: number, cy: number, angle: number) => ({
			x: cx + r * Math.sin(angle),
			y: cy - r * Math.cos(angle),
			angle
		});
		d = this.wrap(d - arc / 2);
		if (d < horizontal) return { x: r + d, y: 0, angle: 0 };
		d -= horizontal;
		if (d < arc) return curve(w - r, r, d / r);
		d -= arc;
		if (d < vertical) return { x: w, y: r + d, angle: quarter };
		d -= vertical;
		if (d < arc) return curve(w - r, h - r, quarter + d / r);
		d -= arc;
		if (d < horizontal) return { x: w - r - d, y: h, angle: 2 * quarter };
		d -= horizontal;
		if (d < arc) return curve(r, h - r, 2 * quarter + d / r);
		d -= arc;
		if (d < vertical) return { x: 0, y: h - r - d, angle: 3 * quarter };
		return curve(r, r, 3 * quarter + (d - vertical) / r);
	}

	nearest(x: number, y: number, from: number) {
		const { width: w, height: h, radius: r, arc } = this;
		const cx = clamp(x, r, w - r),
			cy = clamp(y, r, h - r);
		if (x !== cx && y !== cy) {
			const corner = x < cx ? (y < cy ? 0 : 3) : y < cy ? 1 : 2;
			const angle = Math.atan2(x - cx, cy - y) - corner * quarter + quarter / 2;
			return this.wrap(this.start(corner) + r * Math.atan2(Math.sin(angle), Math.cos(angle)));
		}
		const along = [cx - r, cy - r, w - r - cx, h - r - cy];
		let best = Infinity,
			at = from;
		const distance = (d: number) => Math.min(this.wrap(d - from), this.wrap(from - d));
		along.forEach((v, i) => {
			const d = this.start(i) + arc / 2 + v;
			const pt = this.point(d);
			const cost = Math.hypot(pt.x - x, pt.y - y);
			if (cost < best || (cost === best && distance(d) < distance(at))) {
				best = cost;
				at = d;
			}
		});
		return at;
	}

	glyph(icon: string, d: number, size: number) {
		const { x, y, angle } = this.point(d);
		const [w, h, round = 0] = bounds[icon] ?? [20, 12];
		const diameter = icon === 'jack' || icon === 'dc' || icon === 'antenna' ? size * 0.78 : size;
		const unit = diameter / 24;
		const a = (w / 2 - round) * unit,
			b = (h / 2 - round) * unit,
			r = (round + 0.9) * unit;
		const s = Math.sin(angle),
			c = Math.cos(angle);
		const corner = (u: number, v: number) => ({ x: x + c * u - s * v, y: y + s * u + c * v });
		return {
			x,
			y,
			angle,
			s,
			c,
			a,
			b,
			r,
			diameter,
			corners: [corner(-a, -b), corner(a, -b), corner(a, b), corner(-a, b)]
		};
	}

	closest<T extends Pin>(x: number, y: number, size: number, pins: T[]): T {
		let distance = Infinity,
			closest = pins[0]!;
		for (const p of pins) {
			const cost = edgeDistance({ x, y }, this.glyph(p.icon, p.d, size));
			if (cost < distance) {
				distance = cost;
				closest = p;
			}
		}
		return closest;
	}

	// Для каждой пары ищем границы по настоящим размерам повёрнутых значков. Круг касания сюда не входит.
	zones(icon: string, size: number, neighbors: Pin[]) {
		const spans: Zone[] = [];
		for (const pin of neighbors) {
			const other = this.glyph(pin.icon, pin.d, size);
			const reach = (sign: number) => {
				let a = 0,
					b = 2 * (size + gap);
				for (let n = 0; n < 16; n++) {
					const mid = (a + b) / 2;
					if (clearance(this.glyph(icon, pin.d + sign * mid, size), other) < gap) a = mid;
					else b = mid;
				}
				return b;
			};
			const from = pin.d - reach(-1),
				to = pin.d + reach(1);
			for (const delta of [-this.length, 0, this.length])
				spans.push({ from: from + delta, to: to + delta });
		}
		const union: Zone[] = [];
		for (const span of spans.sort((a, b) => a.from - b.from)) {
			const last = union.at(-1);
			if (last && span.from <= last.to + 0.01) last.to = Math.max(last.to, span.to);
			else union.push(span);
		}
		return union;
	}

	snap(d: number, zones: Zone[]) {
		const obstacle = zones.find((z) => d > z.from && d < z.to);
		if (!obstacle) return d;
		return this.wrap(d - obstacle.from < obstacle.to - d ? obstacle.from : obstacle.to);
	}

	step(d: number, amount: number, zones: Zone[]) {
		const sign = Math.sign(amount);
		const zone =
			sign > 0 ? zones.find((z) => z.to > d + 0.001) : zones.findLast((z) => z.from < d - 0.001);
		if (zone) {
			const before = sign > 0 ? zone.from : zone.to;
			const left = sign * (before - d);
			if (left < 0.12) return this.wrap(sign > 0 ? zone.to : zone.from);
			if (left < Math.abs(amount)) return this.wrap(before);
		}
		return this.wrap(d + amount);
	}
}

export function layout(
	outline: ChecklistOutline,
	items: ChecklistItem[],
	width: number,
	scale: number,
	compact = false
) {
	const positions = portPositions(items);
	const [w, h] = shapes[outline];
	// В мастере занимаем высоту нескольких строк проверки. Для плотных рядов всё ещё можно прокрутить рисунок.
	const initial = compact
		? Math.max(64, Math.min(width, (w * 144 * scale) / h))
		: Math.max(164, Math.min(width, w * scale));
	// В узком окне оставляем место соседям, не уменьшая саму область нажатия кнопки.
	const minSize = Math.min(30 * scale, Math.max(26, Math.round(initial / 9)));
	const size = clamp(initial / 10, minSize, 40 * scale);
	let rim = new Contour(outline, initial);
	const entries = items.flatMap((item) => {
		const position = positions.get(item.key);
		return position && rim.edges.includes(position.side) ? [{ item, position }] : [];
	});
	// Для плотных рядов увеличиваем рисунок до ширины, на которой сохраняется точная раскладка.
	const pinsAt = () =>
		entries
			.map(({ item, position }) => ({ ...item, d: rim.at(position)! }))
			.sort((a, b) => a.d - b.d);
	let pins = pinsAt();
	const crowded = () =>
		pins.length > 1 &&
		pins.some(({ icon, d }, i) => {
			const next = pins[(i + 1) % pins.length]!;
			return clearance(rim.glyph(icon, d, size), rim.glyph(next.icon, next.d, size)) < 2;
		});
	const maxCount = Math.max(
		...rim.edges.map((side) => entries.filter((e) => e.position.side === side).length)
	);
	const limit = Math.max(
		initial * 2,
		(maxCount + 1) * size * 1.6 * Math.max(1, w / shapes[outline][1])
	);
	while (crowded() && rim.width < limit) {
		rim = new Contour(outline, rim.width * 1.08);
		pins = pinsAt();
	}
	// Одинаковые координаты возможны в импортированной форме. Разводим их только на экране.
	if (crowded()) {
		for (const side of rim.edges) {
			const row = pins.filter((p) => positions.get(p.key)!.side === side);
			const a = rim.at({ side, offset: 0 })!,
				b = rim.at({ side, offset: 10000 })!;
			const space = 1.35 * size;
			let min = Math.min(a, b) + space / 2;
			row.forEach((pin, index) => {
				const max = Math.max(a, b) - space * (row.length - index - 0.5);
				pin.d = clamp(pin.d, min, max);
				min = pin.d + space;
			});
		}
	}
	return { rim, size, pins };
}
