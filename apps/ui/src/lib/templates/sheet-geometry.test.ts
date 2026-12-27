// @vitest-environment node
import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import { expect, it } from 'vitest';
import { sameTarget, toSheetPoint } from './sheet-geometry.js';

const page: EditorPage = { width_mm: 297, height_mm: 210, regions: [], issues: [] };
const bounds = (left: number, top: number, width: number, height: number) =>
	({ left, top, width, height }) as DOMRectReadOnly;

it('map_scales_with_the_visible_image', () => {
	expect(toSheetPoint(307, 230, bounds(10, 20, 594, 420), page)).toEqual({ x: 148.5, y: 105 });
	for (const scale of [0.75, 1, 1.5]) {
		const scrolled = bounds(-100, -200, 594 * scale, 420 * scale);
		expect(toSheetPoint(300 * scale - 100, 400 * scale - 200, scrolled, page)).toEqual({
			x: 150,
			y: 200
		});
	}
	// Страница другого размера с округлённой при растрировании высотой.
	expect(
		toSheetPoint(10, 12, bounds(0, 0, 100, 120), { ...page, width_mm: 50, height_mm: 61 })
	).toEqual({ x: 5, y: 6.1 });
});

it('общая часть видна в двух экземплярах и на разных страницах, номер строки остаётся исходным', () => {
	const service: EditorRegion = {
		path: [1, 0, 2],
		role: 'service',
		row: 3,
		part: 'label',
		rect_mm: { x: 10, y: 15, width: 20, height: 6 }
	};
	const client: EditorRegion = {
		...service,
		role: 'client',
		path: [1, 0, 2],
		rect_mm: { ...service.rect_mm, x: 165 }
	};
	expect(sameTarget(service, client)).toBe(true);
	expect(sameTarget(service, { ...client, row: 4 })).toBe(false);
	expect(sameTarget(service, { ...client, row: null })).toBe(false);
	expect(sameTarget(service, { ...client, path: [1] })).toBe(false);
	expect(sameTarget(service, { ...client, path: [1, 1, 2] })).toBe(false);
	expect(sameTarget(service, { ...client, part: 'value' })).toBe(false);
});
