// @vitest-environment node
import { expect, it } from 'vitest';
import {
	type Layout,
	type Run,
	type Box,
	editText,
	formatRuns,
	moveBox,
	blank,
	EditorHistory,
	makeLayer,
	changeBox
} from './editor.js';

const first: Run = { text: '🧰 Блок\n', font: 'golos', size: 11, bold: true };
const second: Run = { text: 'A-12', font: 'sans', size: 15, italic: true };
const box: Box = { x: 1.37, y: 5.32, w: 16, h: 9 };
const initial: Layout = {
	width: 58,
	height: 40,
	layers: [
		{ kind: 'text', ...box, runs: [first, second] },
		{ kind: 'line', ...box }
	]
};

it('смена типа кода и снятие значка отменяются одним шагом', () => {
	const doc = new EditorHistory(initial);
	doc.add(makeLayer('code', initial));
	doc.update({ qr_icon: '2gis' });
	doc.update({ code: 'datamatrix' });
	expect(doc.current?.qr_icon).toBeUndefined();
	doc.undo();
	expect(doc.current).toMatchObject({ code: 'qr', qr_icon: '2gis' });
	doc.redo();
	doc.update({ code: 'qr' });
	expect(doc.current?.qr_icon).toBeUndefined();
});

it('не теряет стили строк и не разрезает суррогатные пары', () => {
	const updated = editText([first, second], '🧰 Блок\nA-120');
	expect(updated).toEqual([first, { ...second, text: 'A-120' }]);
	const split = formatRuns(updated, 1, 3, { underline: true });
	expect(split).toEqual([
		{ ...first, text: '🧰 ', underline: true },
		{ ...first, text: 'Блок\n' },
		updated[1]
	]);
	expect(editText(split, '')).toEqual([{ ...split[0], text: '' }]);
	expect(formatRuns([first, second], 3, 10, { font: 'pt' }).map((r) => r.font)).toEqual([
		'golos',
		'pt',
		'pt',
		'sans'
	]);
	expect(formatRuns([first], 3, 6, { bold: true })).toEqual([first]);
});

it('двойной поворот сохраняет исходные миллиметры. Отмена возвращает слой и выделение', () => {
	const doc = new EditorHistory(initial);
	doc.select(1);
	doc.turn();
	expect(doc.value.width).toBe(40);
	doc.turn();
	expect(doc.value).toEqual(initial);
	doc.update({ x: 2 });
	doc.select(0);
	doc.undo();
	expect(doc.selected).toBe(1);
	expect(doc.value).toEqual(initial);
	doc.redo();
	expect(doc.value.layers[1]?.x).toBe(2);
	doc.select(1);
	doc.move(-1);
	expect(doc.value.layers[0]?.kind).toBe('line');
	doc.duplicate();
	expect(doc.value.layers).toHaveLength(3);
	doc.remove();
	expect(doc.value.layers).toHaveLength(2);
});

it('записывает один шаг перетаскивания и объединяет только соседний ввод в пределах 700 мс', () => {
	const doc = new EditorHistory(initial);
	doc.dragStart();
	doc.drag({ x: 4 });
	doc.drag({ x: 12 });
	doc.dragEnd();
	doc.undo();
	expect(doc.value).toEqual(initial);
	doc.update({ x: 7 }, 'x', 10);
	doc.update({ x: 8 }, 'x', 690);
	doc.update({ x: 9 }, 'x', 1400);
	doc.undo();
	expect(doc.current?.x).toBe(8);
	doc.undo();
	expect(doc.current?.x).toBe(1.37);
	doc.add(makeLayer('code', initial));
	expect(doc.canRedo).toBe(false);
	for (let i = 1; i <= 83; i++) doc.update({ data: String(i) });
	for (let i = 0; i < 81; i++) doc.undo();
	expect(doc.canUndo).toBe(false);
	expect(doc.current?.data).toBe('3');
});

it('привязывает к центру, отпускает по Alt и удерживает все восемь ручек в пределах бумаги', () => {
	const paper = blank(58, 40);
	const b = { x: 1, y: 2, w: 16, h: 6 };
	expect(moveBox(paper, b, 20.2, 15.1, true)).toEqual({ x: 21, y: 17 });
	expect(moveBox(paper, b, 20.2, 15.1, false)).toEqual({ x: 21.2, y: 17.1 });
	expect(moveBox(paper, b, -2, 60, false)).toEqual({ x: 0, y: 34 });
	for (const handle of ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'] as const) {
		const r = changeBox(paper, b, handle, 80, -70);
		expect(r.x).toBeGreaterThanOrEqual(0);
		expect(r.y).toBeGreaterThanOrEqual(0);
		expect(r.w).toBeGreaterThan(0);
		expect(r.h).toBeGreaterThan(0);
		expect(r.x + r.w).toBeLessThanOrEqual(58);
		expect(r.y + r.h).toBeLessThanOrEqual(40);
	}
	const image = changeBox(paper, { ...b, ratio: 2 }, 'se', 60, 12);
	expect(image.w / image.h).toBeCloseTo(2);
});
