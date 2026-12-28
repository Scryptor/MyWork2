import type { Block } from '$api/Block';
import type { BlockPrint } from '$api/BlockPrint';
import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import type { Template } from '$api/Template';
import {
	blockAt,
	insertBlock,
	moveBlock,
	removeBlock,
	replaceBlock,
	type BlockPath
} from './ops.js';
import { columnArea, copySize, horizontalLimit, mm } from './sheet-bounds.js';

export { copySize, mm } from './sheet-bounds.js';

export type Delta = { dx: number; dy: number; point?: { x: number; y: number } };
export type SheetDestination =
	| {
			type: 'picture';
			band: number;
			create?: boolean;
			temporaryBand?: number | null;
			origin?: BlockPath;
			x_mm: number;
			y_mm: number;
	  }
	| ({
			type: 'flow';
			index: number;
			outside?: boolean;
			before_mm?: number;
			shiftOrigin?: { left: number; right: number };
	  } & Delta)
	| { type: 'row'; index: number; outside?: boolean };
export type MoveReason = 'outside' | 'overlap' | 'unsupported' | 'column' | 'quiet';
export type MoveResult =
	{ ok: true; model: Template; path: BlockPath } | { ok: false; reason: MoveReason };
const fail = (reason: MoveReason): MoveResult => ({ ok: false, reason });
const plain: BlockPrint = { band: false, keep_next: false };

export function arrowStep(key: string, shift: boolean): Delta | null {
	const step = shift ? 1 : 0.5;
	switch (key) {
		case 'ArrowLeft':
			return { dx: -step, dy: 0 };
		case 'ArrowRight':
			return { dx: step, dy: 0 };
		case 'ArrowUp':
			return { dx: 0, dy: -step };
		case 'ArrowDown':
			return { dx: 0, dy: step };
		default:
			return null;
	}
}

const sum = (a: number, b: number) => Math.round((a + b) * 1000) / 1000;

// Минимальные высоты для проверки модели из mw-domain/document_template/print.rs.
// Фактические переносы, размеры при данном DPI и тихие зоны проверяет Typst.
function pictureHeight({ body }: Block, width: number, font: number) {
	const printed = (n: number) => Math.round(n * 1000) / 1000;
	const line = (pt: number) => (pt * 0.658 * 25.4) / 72;
	switch (body.type) {
		case 'qr': {
			const side = Math.min(body.size_mm, width);
			const caption = body.caption.trim()
				? printed(Math.max(1, side * 0.1)) + line(0.85 * printed(font))
				: 0;
			return printed(side) + caption;
		}
		case 'logo':
			return body.height_mm;
		case 'barcode': {
			// UPC-A с тихими зонами занимает 113 модулей, защитные штрихи длиннее на пять.
			const widest = Math.max(width / 113, 0.25);
			const moduleWidth = body.stretch ? widest : Math.min(widest, 0.33);
			const digits = body.digits
				? 0.5 + line(printed(Math.min(14, Math.max(7, moduleWidth * 24))))
				: 0;
			return printed(body.height_mm + 5 * moduleWidth) + digits;
		}
		default:
			return 0;
	}
}

// Как в typst_gen/qr.rs, с подписью под кодом дополнительный зазор снизу
// не нужен. При отсутствии изображения этот отступ не резервируется.
function quietZone({ body }: Block, width: number) {
	const border = body.type === 'qr' ? Math.max(1, Math.min(width, body.size_mm) * 0.1) : 0;
	return { border, after: body.type === 'qr' && body.caption.trim() ? 0 : border };
}

function movePicture(
	model: Template,
	target: EditorRegion,
	block: Block,
	at: Extract<SheetDestination, { type: 'picture' }>,
	pages?: EditorPage[]
): MoveResult {
	const from = target.path;
	const old = block.print?.picture;
	const { band, create } = at;
	if (!Number.isInteger(band) || band < 0 || band > model.blocks.length) return fail('unsupported');
	const current = model.blocks[from[0]!]!;
	const same = old && !create && band === from[0];
	// Свободная позиция прежнего рисунка появляется только при явном переносе в участок.
	const width_mm =
		old?.width_mm ??
		(block.body.type === 'logo'
			? block.body.width_mm
			: block.body.type === 'qr'
				? block.body.size_mm
				: Math.max(28.25, mm(target.rect_mm.width)));
	const x_mm = old?.x_mm === at.x_mm ? at.x_mm : mm(at.x_mm),
		y_mm = old?.y_mm === at.y_mm ? at.y_mm : mm(at.y_mm);
	const picture = { x_mm, y_mm, width_mm };
	const copies = from.length === 3 ? current.copies : 'both';
	const parent: Block | undefined = create
		? {
				copies,
				print: { ...plain, band: true, gap_mm: 0 },
				body: { type: 'columns', columns: [[], []], gap_mm: 2 }
			}
		: model.blocks[band];
	if (!parent?.print?.band || parent.body.type !== 'columns' || !parent.body.columns[1])
		return fail('unsupported');
	// Не расширяем видимость рисунка, который скрывала вся исходная колонка.
	if (!same && copies !== parent.copies && block.copies === 'both') return fail('unsupported');
	const { width, height } = copySize(model);
	const { left_mm = 0, right_mm = 0, before_mm = 0 } = parent.print;
	const minimum = pictureHeight(block, width_mm, model.font_size_pt);
	if (!minimum) return fail('unsupported');
	const h = Math.max(target.rect_mm.height, minimum);
	if (
		!Number.isFinite(x_mm) ||
		!Number.isFinite(y_mm) ||
		x_mm < left_mm ||
		y_mm < 0 ||
		x_mm + width_mm > width - right_mm + 0.0001 ||
		y_mm + h > height - before_mm + 0.0001
	)
		return fail('outside');
	// Как в PrintArea::for_copy, обычный акт приёма можно разово напечатать в двух экземплярах.
	const singleOnly = model.layout === 'one_per_page' && model.kind !== 'intake_act';
	const visible = same
		? pages?.flatMap((page) =>
				page.regions.filter((r) => r.part === 'graphic' && r.path[0] === band && r.path[1] === 1)
			)
		: undefined;
	const margin = quietZone(block, width_mm);
	for (const [i, other] of parent.body.columns[1].entries()) {
		const pos = other.print?.picture;
		if (!pos || (same && i === from[2])) continue;
		const filters = [block.copies, other.copies, parent.copies];
		const shareCopy = singleOnly
			? filters.every((filter) => filter === 'both')
			: !filters.includes('client') || !filters.includes('service');
		if (!shareCopy) continue;
		if (
			x_mm + 0.0001 < pos.x_mm + pos.width_mm &&
			x_mm + width_mm > pos.x_mm + 0.0001 &&
			y_mm + 0.0001 < pos.y_mm + pictureHeight(other, pos.width_mm, model.font_size_pt) &&
			y_mm + h > pos.y_mm + 0.0001
		)
			return fail('overlap');
		if (!visible?.length || (block.body.type !== 'qr' && other.body.type !== 'qr')) continue;
		const neighbour = quietZone(other, pos.width_mm);
		const gap = Math.max(margin.border, neighbour.border);
		if (
			x_mm + 0.0005 >= pos.x_mm + pos.width_mm + gap ||
			x_mm + width_mm + gap <= pos.x_mm + 0.0005
		)
			continue;
		for (const region of visible) {
			if (region.path[2] !== i) continue;
			const active = visible.find((r) => r.path[2] === from[2] && r.role === region.role);
			if (!active) continue;
			if (
				y_mm + 0.0005 <
					pos.y_mm + region.rect_mm.height + Math.max(neighbour.after, margin.border) &&
				y_mm + active.rect_mm.height + Math.max(margin.after, neighbour.border) > pos.y_mm + 0.0005
			)
				return fail('quiet');
		}
	}
	const print = { ...(block.print ?? plain), picture };
	delete print.before_mm;
	delete print.left_mm;
	delete print.right_mm;
	let next = replaceBlock(model, from, { ...block, print });
	if (same) return { ok: true, model: next, path: from };
	let source: BlockPath = from;
	if (create) {
		next = insertBlock(next, [band], parent);
		if (band <= from[0]!) source = [from[0]! + 1, ...from.slice(1)];
	}
	const index = source.length === 1 && source[0]! < band ? band - 1 : band;
	// Индекс родной шапки сдвинут, если перед ней появился временный участок.
	const home = at.origin;
	const originalIndex = band - Number(at.temporaryBand != null && at.temporaryBand < band);
	const end = parent.body.columns[1].length;
	const child =
		!create && home?.length === 3 && home[1] === 1 && home[0] === originalIndex
			? Math.min(home[2]!, end)
			: end;
	const path = [index, 1, child];
	const moved = moveBlock(next, source, path);
	if (moved === next) return fail('unsupported');
	// Только участок, созданный текущей правкой для этого рисунка. Пустые
	// участки пользователя в том числе рядом с ним сохраняются как есть.
	if (from.length === 3 && at.temporaryBand === from[0]) {
		const previous = source[0]!;
		const vacant = moved.blocks[previous];
		if (
			vacant?.print?.band &&
			vacant.body.type === 'columns' &&
			vacant.body.columns.every((c) => !c.length)
		) {
			return {
				ok: true,
				model: removeBlock(moved, [previous]),
				path: [index - Number(previous < index), 1, child]
			};
		}
	}
	return { ok: true, model: moved, path };
}

/** Даже пустой print отличает новую раскладку от старой. Убираем его
 * только если он временно появился в этой правке из-за отступов. */
export function withPrint(block: Block, print: BlockPrint, origin: Block): Block {
	const next: Block = { ...block, print };
	if (!origin.print && !print.keep_next && !print.band && Object.keys(print).length === 2)
		delete next.print;
	return next;
}

function moveFlow(
	model: Template,
	target: EditorRegion,
	block: Block,
	at: Extract<SheetDestination, { type: 'flow' }>,
	origin: Block
): MoveResult {
	const { body } = block;
	const { path } = target;
	const parent = path.length === 3 ? model.blocks[path[0]!] : null;
	const columns = parent?.body.type === 'columns' ? parent.body : null;
	const list = columns ? columns.columns[path[1]!] : model.blocks;
	if (
		!list?.[at.index] ||
		!Number.isFinite(at.dx) ||
		!Number.isFinite(at.dy) ||
		block.print?.picture ||
		body.type === 'typst_code' ||
		body.type === 'columns'
	)
		return fail('unsupported');
	const dx = mm(at.dx),
		dy = mm(at.dy);
	const before = block.print?.before_mm ?? 0;
	const moved = at.index !== path.at(-1);
	const print = { ...(block.print ?? plain) };
	const nextBefore =
		at.before_mm ?? (at.index < path.at(-1)! ? 0 : dy ? Math.max(0, sum(before, dy)) : before);
	if (!Number.isFinite(nextBefore) || nextBefore < 0) return fail('outside');
	if (before !== nextBefore) print.before_mm = nextBefore;
	if (dx) {
		if (target.part === 'graphic' && columns && !parent?.print?.band) {
			const limit = horizontalLimit(model, target, dx);
			if (limit) return fail(limit);
		}
		// Рамка текста и сетка обведены с двух сторон границы. Не съедаем
		// предусмотренные формой 0,11 и 0,08 мм даже при движении влево.
		const floor =
			body.type === 'text' && body.frame ? 0.11 : body.type === 'fields' && body.grid ? 0.08 : 0;
		const left = print.left_mm ?? 0,
			right = print.right_mm ?? 0;
		let l = left,
			r = right;
		const image =
			body.type === 'logo' ||
			body.type === 'barcode' ||
			body.type === 'qr' ||
			body.type === 'pattern';
		if (image && body.align === 'right') r = sum(r, -dx);
		else if (image && body.align === 'left') l = sum(l, dx);
		else {
			const shift = image ? dx * 2 : dx;
			const less = shift > 0 ? Math.max(0, r - floor) : Math.max(0, l - floor);
			const shrink = Math.min(Math.abs(shift), less);
			if (shift > 0) {
				l = sum(l, shift - shrink);
				r = sum(r, -shrink);
			} else {
				l = sum(l, -shrink);
				r = sum(r, -shift - shrink);
			}
		}
		// Разность боковых отступов задаёт сдвиг. При возврате в исходную
		// позицию берём оба исходных значения, включая авторские нули под
		// рамкой или сеткой и отступы, которые уменьшились в первом шаге.
		const homeLeft = at.shiftOrigin?.left ?? origin.print?.left_mm ?? 0;
		const homeRight = at.shiftOrigin?.right ?? origin.print?.right_mm ?? 0;
		if (sum(l, -r) === sum(homeLeft, -homeRight)) {
			l = homeLeft;
			r = homeRight;
		}
		if (l < 0 || r < 0) return fail('outside');
		if (l !== left) print.left_mm = l;
		if (r !== right) print.right_mm = r;
	}
	const { width, height } = copySize(model);
	const column = columnArea(model, path);
	const available =
		column?.width ?? width - (parent?.print?.left_mm ?? 0) - (parent?.print?.right_mm ?? 0);
	const minimum = body.type === 'barcode' ? 28.25 : body.type === 'logo' ? body.width_mm : 10;
	if ((print.left_mm ?? 0) + (print.right_mm ?? 0) + minimum > available + 0.0001)
		return fail(column ? 'column' : 'outside');
	if ((print.before_mm ?? 0) >= height - (parent?.print?.before_mm ?? 0)) return fail('outside');
	// При обратном движении возвращаем явные нули из начала правки,
	// даже если между шагами пришла новая карта с ненулевым отступом.
	for (const side of ['left_mm', 'right_mm', 'before_mm'] as const) {
		if (print[side] === 0 && origin.print?.[side] !== 0 && block.print?.[side] !== 0)
			delete print[side];
	}
	const changed = withPrint(block, print, origin);
	const next = dx || before !== nextBefore ? replaceBlock(model, path, changed) : model;
	if (!moved) return { ok: true, model: next, path };
	const to = [...path.slice(0, -1), at.index];
	const result = moveBlock(next, path, to);
	return result === next ? fail('unsupported') : { ok: true, model: result, path: to };
}

export function moveOnSheet(
	model: Template,
	target: EditorRegion,
	destination: SheetDestination,
	origin?: Block,
	pages?: EditorPage[]
): MoveResult {
	const { path, row } = target;
	const block = blockAt(model, path);
	if (!block) return fail('unsupported');
	if (destination.type !== 'picture' && destination.outside) return fail('outside');
	if (destination.type === 'row') {
		if (
			row === null ||
			block.body.type !== 'fields' ||
			!block.body.rows[row] ||
			!block.body.rows[destination.index]
		)
			return fail('unsupported');
		const rows = [...block.body.rows];
		rows.splice(destination.index, 0, rows.splice(row, 1)[0]!);
		return {
			ok: true,
			model: replaceBlock(model, path, { ...block, body: { ...block.body, rows } }),
			path
		};
	}
	if (row !== null) return fail('unsupported');
	return destination.type === 'picture'
		? movePicture(model, target, block, destination, pages)
		: moveFlow(model, target, block, destination, origin ?? block);
}
