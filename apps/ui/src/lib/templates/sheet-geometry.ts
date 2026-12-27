import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import type { Template } from '$api/Template';
import { blockAt } from './ops.js';

/** Границы берём у PNG в том же пространстве, что и clientX/Y. Подпись страницы сюда не входит. */
export function toSheetPoint(
	clientX: number,
	clientY: number,
	bounds: DOMRectReadOnly,
	page: EditorPage
) {
	return {
		x: ((clientX - bounds.left) * page.width_mm) / bounds.width,
		y: ((clientY - bounds.top) * page.height_mm) / bounds.height
	};
}

export type SheetPart = Readonly<Pick<EditorRegion, 'part' | 'row'>>;
export type SheetTarget = SheetPart & { path: readonly number[] };

/** Один источник у нескольких страниц и разных экземпляров. */
export function sameTarget(a: SheetTarget, b: SheetTarget): boolean {
	return (
		a.part === b.part &&
		a.row === b.row &&
		a.path.length === b.path.length &&
		a.path.every((v, i) => v === b.path[i])
	);
}

/** Растр округляется до пикселя по каждой оси независимо. */
export function matchesImage(page: EditorPage, png: HTMLImageElement, dpi: number): boolean {
	const matches = (mm: number, pixels: number) =>
		mm > 0 && pixels > 0 && Math.abs((mm * dpi) / 25.4 - pixels) <= 1;
	return matches(page.width_mm, png.naturalWidth) && matches(page.height_mm, png.naturalHeight);
}

function visible(template: Template, region: EditorRegion) {
	const { path, role, part, row } = region;
	const block = blockAt(template, path);
	if (!block || (block.copies !== 'both' && block.copies !== role)) return false;
	const parent = template.blocks[path[0]!];
	if (parent && parent.copies !== 'both' && parent.copies !== role) return false;
	const body = block.body;
	if (part === 'label' || part === 'value')
		return body.type === 'fields' && row !== null && !!body.rows[row];
	if (row !== null) return false;
	if (part === 'signature_left' || part === 'signature_right') return body.type === 'signatures';
	if (part === 'text') return body.type === 'text';
	if (part === 'graphic') return ['barcode', 'logo', 'qr', 'pattern'].includes(body.type);
	return part === 'block' && ['separator', 'copy_label', 'typst_code'].includes(body.type);
}

export function sheetRegions(page: EditorPage, template?: Template) {
	if (page.issues.some((issue) => issue.code === 'region_limit')) return [];
	const ambiguous = new Set(
		page.issues.filter((i) => i.code === 'ambiguous').map((i) => i.path.join('.'))
	);
	const parents = new Set(page.regions.filter((r) => r.path.length > 1).map((r) => r.path[0]));
	return page.regions.filter((region) => {
		const { path, part, rect_mm: r } = region;
		if (part === 'block' && path.length === 1 && parents.has(path[0])) return false;
		if (ambiguous.has(path.join('.')) || (template && !visible(template, region))) return false;
		return (
			r.width > 0 &&
			r.height > 0 &&
			r.x >= 0 &&
			r.y >= 0 &&
			r.x + r.width <= page.width_mm + 0.001 &&
			r.y + r.height <= page.height_mm + 0.001
		);
	});
}
