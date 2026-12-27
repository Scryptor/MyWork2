import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import type { RectMm } from '$api/RectMm';
import type { Template } from '$api/Template';
import { blockAt, type BlockPath } from './ops.js';
import { sameTarget, sheetRegions, type SheetTarget } from './sheet-geometry.js';
import { copySize, mm, type Delta, type SheetDestination } from './sheet-move.js';

const end = (r: RectMm) => r.y + r.height;
const samePath = (a: BlockPath, b: BlockPath) =>
	a.length === b.length && a.every((v, i) => v === b[i]);
function union(a: RectMm, b: RectMm): RectMm {
	const x = Math.min(a.x, b.x),
		y = Math.min(a.y, b.y);
	return {
		x,
		y,
		width: Math.max(a.x + a.width, b.x + b.width) - x,
		height: Math.max(end(a), end(b)) - y
	};
}

/** У таблицы отдельные метки ячеек. Для перемещения целиком объединяем только
 * видимые ячейки этой таблицы, роли и страницы, не перекрывая кнопки строк. */
export function tableRegion(page: EditorPage, cell: EditorRegion): EditorRegion | null {
	const rects = page.regions
		.filter((r) => r.role === cell.role && r.row !== null && samePath(r.path, cell.path))
		.map((r) => r.rect_mm);
	return rects.length ? { ...cell, part: 'block', row: null, rect_mm: rects.reduce(union) } : null;
}

export function selectedRegions(
	page: EditorPage,
	regions: EditorRegion[],
	selected?: SheetTarget | null
): EditorRegion[] {
	if (!selected) return [];
	if (selected.part !== 'block') return regions.filter((r) => sameTarget(selected, r));
	const result = [] as EditorRegion[];
	for (const region of regions) {
		if (!samePath(region.path, selected.path) || result.some((r) => r.role === region.role))
			continue;
		const match = region.row === null ? region : tableRegion(page, region);
		if (match && sameTarget(selected, match)) result.push(match);
	}
	return result;
}

type Track = 'row' | 'block' | 'column';
function neighbours(page: EditorPage, target: EditorRegion, track: Track) {
	const rects = new Map<number, RectMm>();
	for (const r of page.regions) {
		if (r.role !== target.role) continue;
		if (track === 'row' && (!samePath(r.path, target.path) || r.row === null)) continue;
		if (track === 'column' && (r.path[0] !== target.path[0] || r.path[1] !== target.path[1]))
			continue;
		const index = track === 'row' ? r.row! : track === 'column' ? r.path[2]! : r.path[0]!;
		const prev = rects.get(index);
		rects.set(index, prev ? union(prev, r.rect_mm) : r.rect_mm);
	}
	return [...rects].sort(([a], [b]) => a - b).map(([index, rect]) => ({ index, rect }));
}

function bandTop(
	model: Template,
	page: EditorPage,
	target: EditorRegion,
	index: number,
	fallback: number
) {
	if (!model.blocks[index]?.print?.band) return fallback;
	for (const r of page.regions) {
		if (r.role !== target.role || r.path[0] !== index || r.path[1] !== 1) continue;
		const pos = blockAt(model, r.path)?.print?.picture;
		if (pos && !page.issues.some((issue) => samePath(issue.path, r.path)))
			return r.rect_mm.y - pos.y_mm;
	}
	return fallback;
}

function pictureDestination(
	model: Template,
	page: EditorPage,
	target: EditorRegion,
	delta: Delta
): SheetDestination | null {
	const { path, rect_mm: rect } = target;
	const block = blockAt(model, path)!;
	const pos = block.print?.picture;
	const { dx, dy } = delta;
	const { width, height } = copySize(model);
	const { top, left } = model.page.margins_mm;
	// В прежних шаблонах при переполнении клиент мог оказаться слева на отдельном листе.
	const pairedX = model.layout === 'two_across' && rect.x >= left + width + 4;
	const pairedY =
		model.layout === 'two_per_a4' &&
		page.regions.some((r) => r.role === 'service') &&
		target.role === 'client';
	const x_mm =
		pos && !dx ? pos.x_mm : mm((pos?.x_mm ?? rect.x - left - (pairedX ? width + 8 : 0)) + dx);
	const y = rect.y + dy;
	const start = top + (pairedY ? height + 8 : 0);
	const same = {
		type: 'picture' as const,
		band: path[0]!,
		x_mm,
		y_mm: pos && !dy ? pos.y_mm : mm((pos?.y_mm ?? 0) + dy)
	};
	if (y < start - 0.05 || y + rect.height > start + height + 0.05) return { ...same, y_mm: -1 };
	if (!dy && pos) return same;
	// Цель выбирает указатель. Область большого блока не должна оказаться
	// одновременно и верхним отступом перед рисунком, и самой таблицей.
	const cursor = delta.point?.y ?? y + rect.height / 2;
	const blocks = neighbours(page, target, 'block');
	const anchor = blocks.findLast(
		(b) => bandTop(model, page, target, b.index, b.rect.y) <= cursor + 0.05
	);
	if (!anchor) {
		if (pos && mm(pos.y_mm + dy) >= 0) return same;
		if (!pos) return null;
		return { ...same, y_mm: -1 };
	}
	if (anchor.index === path[0]) return pos ? same : null;
	const after =
		!model.blocks[anchor.index]?.print?.band && cursor > anchor.rect.y + anchor.rect.height / 2;
	const index = after ? anchor.index + 1 : anchor.index;
	const neighbour = blocks.find((b) => b.index === index);
	const existing = !!neighbour && !!model.blocks[index]?.print?.band;
	const origin = existing ? bandTop(model, page, target, index, neighbour!.rect.y) : 0;
	return {
		type: 'picture',
		band: index,
		create: !existing,
		x_mm,
		y_mm: existing ? Math.max(0, mm(y - origin)) : 0
	};
}

/** Все индексы здесь исходные. Отдельно выбираем соседей на нужном экземпляре,
 * поэтому пропущенная строка и повторяющиеся названия не меняют цель жеста. */
export function destinationFor(
	model: Template,
	page: EditorPage,
	target: EditorRegion,
	delta: Delta,
	keyboard: boolean,
	verticalSteps: readonly number[] = [delta.dy],
	pages: EditorPage[] = [page]
): SheetDestination {
	const { path, row } = target;
	if (row !== null && keyboard) {
		// Последняя строка страницы может продолжаться на следующей.
		// В серии шагов учитываем номер такой строки один раз.
		const indices = new Set<number>();
		for (const sheet of pages) {
			for (const r of sheetRegions(sheet, model)) {
				if (r.role === target.role && r.row !== null && samePath(r.path, path)) indices.add(r.row);
			}
		}
		const rows = [...indices].sort((a, b) => a - b);
		const source = rows.indexOf(row);
		const rowSteps = verticalSteps.reduce((count, n) => count + Math.sign(n), 0);
		const at = Math.max(0, Math.min(rows.length - 1, source + rowSteps));
		return { type: 'row', index: source < 0 ? row : rows[at]! };
	}
	const block = blockAt(model, path);
	const dx = mm(delta.dx),
		dy = mm(delta.dy);
	if (block && target.part === 'graphic' && block.body.type !== 'pattern') {
		const picture = pictureDestination(model, page, target, { dx, dy, point: delta.point });
		if (picture) return picture;
	}
	const track = row !== null ? 'row' : path.length === 1 ? 'block' : 'column';
	const list = neighbours(page, target, track);
	const index = row ?? path.at(-1)!;
	const source = list.findIndex((b) => b.index === index);
	const rect = list[source]?.rect ?? target.rect_mm;
	const y = delta.point?.y ?? rect.y + rect.height / 2 + dy;
	if (!keyboard) {
		const { width, height } = copySize(model);
		const { left, top } = model.page.margins_mm;
		const x = delta.point?.x ?? target.rect_mm.x + target.rect_mm.width / 2 + dx;
		const startX =
			left + (model.layout === 'two_across' && rect.x >= left + width + 4 ? width + 8 : 0);
		const startY =
			top +
			(model.layout === 'two_per_a4' &&
			target.role === 'client' &&
			page.regions.some((r) => r.role === 'service')
				? height + 8
				: 0);
		if (x < startX || x > startX + width || y < startY || y > startY + height)
			return row === null
				? { type: 'flow', index, dx, dy, outside: true }
				: { type: 'row', index, outside: true };
	}
	if (keyboard) {
		// Шаг с Shift может целиком израсходовать отступ. Следующий шаг
		// поднимает блок на одно место независимо от времени ответа сервера.
		let before = block?.print?.before_mm ?? 0;
		let at = source;
		for (const step of verticalSteps) {
			if (step < 0 && before === 0) at = Math.max(0, at - 1);
			else if (step) before = Math.max(0, Math.round((before + step) * 1000) / 1000);
		}
		return { type: 'flow', index: list[at]?.index ?? index, dx, dy, before_mm: before };
	}
	let to = index;
	if (dy < 0) {
		const hit = list.slice(0, source).find((b) => y < end(b.rect));
		to = hit?.index ?? index;
	} else if (dy > 0) {
		const hit = list.slice(source + 1).findLast((b) => y > b.rect.y);
		to = hit?.index ?? index;
	}
	if (row !== null) return { type: 'row', index: to };
	return { type: 'flow', index: to, dx, dy: to === index ? dy : 0 };
}

export type SheetGuide = {
	target: EditorRegion;
	delta: Delta;
	destination: SheetDestination;
	invalid: boolean;
};

/** Обе рамки рисуем на исходной картинке до ответа сервера. Линия вставки
 * идёт по краю строки или соседнего блока каждой копии на этой странице. */
export function guideFor(page: EditorPage, guide: SheetGuide, model?: Template) {
	const { target, delta, destination } = guide;
	return selectedRegions(page, page.regions, target).map((region) => {
		const { path, row } = region;
		const track = row !== null ? 'row' : path.length === 1 ? 'block' : 'column';
		const siblings = neighbours(page, region, track);
		const index = row ?? path.at(-1)!;
		const rect = siblings.find((b) => b.index === index)?.rect ?? region.rect_mm;
		const moved = { ...rect, x: rect.x + delta.dx, y: rect.y + delta.dy };
		if (destination.type === 'picture') {
			if (destination.band === path[0] && !destination.create) return { rect: moved };
			const blocks = neighbours(page, region, 'block');
			const next = blocks.find((b) => b.index >= destination.band);
			const prev = blocks.findLast((b) => b.index < destination.band);
			const edge = next?.rect.y ?? (prev && end(prev.rect));
			const span = next?.rect ?? prev?.rect;
			if (edge === undefined || !span) return { rect: moved };
			const y =
				model && !destination.create ? bandTop(model, page, region, destination.band, edge) : edge;
			return {
				rect: { ...moved, y: y + destination.y_mm },
				line: destination.create ? { x: span.x, y, width: span.width } : undefined
			};
		}
		if (destination.index === index) return { rect: moved };
		const other = siblings.find((b) => b.index === destination.index)?.rect;
		if (!other) return { rect: moved };
		const y = destination.index > index ? end(other) : other.y;
		return { rect: moved, line: { x: other.x, y, width: other.width } };
	});
}
