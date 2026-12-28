import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import type { RectMm } from '$api/RectMm';
import type { Template } from '$api/Template';
import { ru } from '#lib/i18n/ru.js';
import { formatMm } from '#lib/print/settings.svelte.js';
import { blockAt, type BlockPath } from './ops.js';
import { sameTarget } from './sheet-geometry.js';
import type { Delta, MoveReason, SheetDestination } from './sheet-move.js';

export const mm = (value: number) => Math.round(value * 10) / 10;
const gap = 8;
const epsilon = 0.001;
export function copySize({ page, layout }: Template) {
	const size = page.size;
	const [w, h] =
		size === 'a4'
			? [210, 297]
			: size === 'a5'
				? [148, 210]
				: [size.custom.width_mm, size.custom.height_mm];
	const { left, top, right, bottom } = page.margins_mm;
	const width = (page.landscape ? h : w) - left - right;
	const height = (page.landscape ? w : h) - top - bottom;
	return {
		width: layout === 'two_across' ? (width - gap) / 2 : width,
		height: layout === 'two_per_a4' ? (height - gap) / 2 : height
	};
}

// У старого шаблона на отдельной странице клиент может оказаться слева.
// Для двух копий друг под другом обе начинаются сверху после разрыва.
function copyLeft(model: Template, region: EditorRegion, width: number) {
	const { left } = model.page.margins_mm;
	return model.layout === 'two_across' && region.rect_mm.x >= left + width + gap / 2
		? left + width + gap
		: left;
}

export function copyRect(model: Template, page: EditorPage, target: EditorRegion): RectMm {
	const { width, height } = copySize(model);
	const { top } = model.page.margins_mm;
	const lower =
		model.layout === 'two_per_a4' &&
		target.role === 'client' &&
		(page.regions.some((r) => r.role === 'service') ||
			(target.rect_mm.y >= top + height + gap - epsilon &&
				!page.regions.some(
					(r) => r.role === 'client' && r.rect_mm.y < top + height + gap - epsilon
				)));
	return { x: copyLeft(model, target, width), y: lower ? top + height + gap : top, width, height };
}

// Перед одним и тем же рисунком может быть строка, видимая только на одной копии.
// Проверяем жест на всех видимых копиях, включая отдельные страницы.
export function verticalExcess(
	model: Template,
	page: EditorPage,
	target: EditorRegion,
	dy: number,
	pages: EditorPage[] = [page]
) {
	let above = 0,
		below = 0;
	function check(sheet: EditorPage, r: EditorRegion) {
		const copy = copyRect(model, sheet, r);
		const y = r.rect_mm.y + dy - copy.y;
		above = Math.max(above, -y);
		below = Math.max(below, y + r.rect_mm.height - copy.height);
	}
	check(page, target);
	if (target.part === 'graphic' || (target.row === null && dy < 0)) {
		// Берём начало блока на другой копии, пропускаем продолжения
		// многостраничного текста, которые сами начинаются у верхнего поля.
		const seen = new Set([target.role]);
		for (const sheet of pages)
			for (const r of sheet.regions) {
				if (r === target || !sameTarget(r, target)) continue;
				if (target.part !== 'graphic' && seen.has(r.role)) continue;
				check(sheet, r);
				seen.add(r.role);
			}
	}
	return { above, below };
}

// На участке рисунков две группы блоков логические. Только обычные колонки
// имеют собственные фиксированные границы на листе.
export function columnArea(model: Template, path: BlockPath) {
	const parent = model.blocks[path[0]!];
	if (path.length !== 3 || parent?.body.type !== 'columns' || parent.print?.band) return null;
	const { columns, gap_mm } = parent.body;
	const left = parent.print?.left_mm ?? 0,
		right = parent.print?.right_mm ?? 0;
	const width =
		(copySize(model).width - left - right - (columns.length - 1) * gap_mm) / columns.length;
	return { x: left + path[1]! * (width + gap_mm), width };
}

export function horizontalLimit(model: Template, target: EditorRegion, dx: number) {
	const { width } = copySize(model);
	const x = target.rect_mm.x + dx - copyLeft(model, target, width);
	const end = x + target.rect_mm.width;
	if (x < -epsilon || end > width + epsilon) return 'outside';
	const col = columnArea(model, target.path);
	if (col && (x < col.x - epsilon || end > col.x + col.width + epsilon)) return 'column';
	return null;
}

type Frame = { rect: RectMm; columns: RectMm[] };
export function sheetBounds(model: Template, page: EditorPage, path?: BlockPath): Frame[] {
	const { width, height } = copySize(model);
	const { left, top } = model.page.margins_mm;
	if (width <= 0 || height <= 0) return [];
	const frames: Frame[] = [];
	const roles = new Set(page.regions.map((r) => r.role));
	const parent = path && model.blocks[path[0]!];
	for (const role of roles) {
		const first = page.regions.find((r) => r.role === role)!;
		const rect = copyRect(model, page, first);
		const columns: RectMm[] = [];
		if (path && parent?.body.type === 'columns' && !parent.print?.band) {
			let start = Infinity,
				end = -Infinity;
			for (const r of page.regions) {
				if (r.role !== role || r.path[0] !== path[0]) continue;
				start = Math.min(start, r.rect_mm.y);
				end = Math.max(end, r.rect_mm.y + r.rect_mm.height);
			}
			if (end > start)
				for (let i = 0; i < parent.body.columns.length; i++) {
					const area = columnArea(model, [path[0]!, i, 0])!;
					if (area.width > 0)
						columns.push({ x: rect.x + area.x, y: start, width: area.width, height: end - start });
				}
		}
		frames.push({ rect, columns });
	}
	if (!frames.length) {
		const rect = { x: left, y: top, width, height };
		frames.push({ rect, columns: [] });
		if (model.layout === 'two_across')
			frames.push({ rect: { ...rect, x: left + width + gap }, columns: [] });
		if (model.layout === 'two_per_a4')
			frames.push({ rect: { ...rect, y: top + height + gap }, columns: [] });
	}
	return frames;
}

export function moveMessage(
	model: Template,
	page: EditorPage,
	target: EditorRegion,
	delta: Delta,
	reason: MoveReason,
	pages?: EditorPage[],
	destination?: SheetDestination
): string {
	const t = ru.templates;
	if (reason === 'quiet') return t.sheetQuiet;
	if (reason === 'overlap') return t.sheetOverlap;
	if (reason === 'unsupported') return t.sheetMoveUnsupported;
	const block = blockAt(model, target.path);
	const copy = copyRect(model, page, target);
	const dx = mm(delta.dx),
		dy = mm(delta.dy);
	const position = block?.print?.picture;
	const picture = destination?.type === 'picture' ? destination : null;
	const slot = picture?.create ? undefined : model.blocks[picture?.band ?? target.path[0]!]?.print;
	const column = columnArea(model, target.path);
	const inColumn =
		column &&
		!picture &&
		(reason === 'column' ||
			(target.part === 'graphic' && horizontalLimit(model, target, dx) === 'column'));
	const left = inColumn ? column.x : position || picture ? (slot?.left_mm ?? 0) : 0;
	const right = inColumn
		? left + column.width
		: copy.width - (position || picture ? (slot?.right_mm ?? 0) : 0);
	const x =
		picture?.x_mm ??
		(position ? (dx ? mm(position.x_mm + dx) : position.x_mm) : target.rect_mm.x - copy.x + dx);
	const width = position?.width_mm ?? target.rect_mm.width;
	const messages: string[] = [];
	const distance = (n: number) => formatMm(Math.ceil((n - 0.0001) * 10) / 10);
	if (reason === 'outside') {
		const { above, below } = verticalExcess(model, page, target, dy, pages);
		const before =
			position && (!picture || (!picture.create && picture.band === target.path[0]))
				? Math.max(above, -mm(position.y_mm + dy))
				: above;
		if (before > epsilon) messages.push(t.sheetDown(distance(before)));
		else if (below > epsilon) messages.push(t.sheetUp(distance(below)));
	}
	if (inColumn && block)
		messages.push(t.sheetColumnLimit(t.blockTypes[block.body.type], target.path[1]! + 1));
	if (x < left - epsilon) messages.push(t.sheetRight(distance(left - x)));
	else if (x + width > right + epsilon) messages.push(t.sheetLeft(distance(x + width - right)));
	if (reason === 'outside' && messages.length) messages.unshift(t.sheetBeyondEdge);
	return messages.join(' ') || t.sheetOutside;
}
