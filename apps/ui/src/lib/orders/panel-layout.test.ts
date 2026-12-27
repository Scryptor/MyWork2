// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { orderPanelLayout } from './panel-layout.js';

describe('размеры заказа с учётом масштаба интерфейса', () => {
	it.each([
		[390, 390, 1],
		[600, 390, 1],
		[1024, 448, 1],
		[1280, 660, 1],
		[1366, 746, 2],
		[1600, 980, 2],
		[1920, 1248, 3],
		[2056, 1336, 3],
		[3440, 1440, 3]
	])('окно %i, панель %i, колонок %i', (viewport, width, columns) => {
		expect(orderPanelLayout(viewport, false)).toEqual({ width, columns });
	});
	it('разворот использует всю ширину и заново выбирает число колонок', () => {
		expect(orderPanelLayout(1024, true)).toEqual({ width: 1024, columns: 2 });
		expect(orderPanelLayout(1280, true)).toEqual({ width: 1280, columns: 3 });
	});
});
