// @vitest-environment node
import { describe, expect, it } from 'vitest';
import type { Block } from '$api/Block';
import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import type { Template } from '$api/Template';
import { newBlock } from './defaults.js';
import { blockAt, flatten } from './ops.js';
import { arrowStep, moveOnSheet, type MoveResult } from './sheet-move.js';
import { destinationFor, guideFor, tableRegion } from './sheet-placement.js';

const plain = { band: false, keep_next: false };
const qr: Block = {
	copies: 'both',
	body: { type: 'qr', size_mm: 17, caption: '', link: '{ссылка.yandex_maps}', align: 'right' },
	print: { ...plain, picture: { x_mm: 121.5, y_mm: 0, width_mm: 17 } }
};
const bars: Block = {
	...newBlock('barcode'),
	print: { ...plain, picture: { x_mm: 78.5, y_mm: 0, width_mm: 40 } }
};
const band = (images: Block[] = []): Block => ({
	copies: 'both',
	body: { type: 'columns', columns: [[], images], gap_mm: 2 },
	print: { ...plain, band: true }
});
const title = newBlock('text');
if (title.body.type === 'text') title.body.frame = true;
title.print = { ...plain, left_mm: 0.11, right_mm: 0.11 };
const fields: Block = {
	copies: 'both',
	body: {
		type: 'fields',
		rows: ['А', 'Скрыто', 'Скрыто', 'Б', 'В'].map((label, i) => ({
			label,
			value: String(i),
			hide_if_empty: i === 1 || i === 2,
			bold: false
		})),
		grid: true
	},
	print: { ...plain, left_mm: 0.08, right_mm: 0.08 }
};
const original: Template = {
	kind: 'issue_act',
	layout: 'two_across',
	page: { size: 'a4', landscape: true, margins_mm: { left: 6, right: 6, top: 6, bottom: 0 } },
	font_size_pt: 8,
	blocks: [band([bars, qr]), title, fields, band()]
};
const code: EditorRegion = {
	path: [0, 1, 1],
	part: 'graphic',
	row: null,
	role: 'client',
	rect_mm: { x: 274, y: 6, width: 17, height: 17 }
};
const heading: EditorRegion = {
	...code,
	path: [1],
	part: 'text',
	rect_mm: { x: 152.5, y: 30, width: 138.5, height: 7 }
};
const cell = (row: number, y: number): EditorRegion => ({
	...code,
	path: [2],
	part: 'value',
	row,
	rect_mm: { x: 183, y, width: 108, height: 5 }
});
const page: EditorPage = {
	width_mm: 297,
	height_mm: 210,
	issues: [],
	regions: [
		code,
		heading,
		cell(0, 39),
		cell(3, 44),
		cell(4, 49),
		{ ...cell(0, 39), part: 'label', rect_mm: { x: 152.5, y: 39, width: 30.5, height: 5 } },
		{ ...cell(1, 40), role: 'service' }
	]
};
const success = (result: MoveResult) => {
	if (!result.ok) throw Error(result.reason);
	return result;
};
const move = (target: EditorRegion, dx: number, dy: number, keyboard = false) => {
	const dest = destinationFor(original, page, target, { dx, dy }, keyboard);
	return moveOnSheet(original, target, dest);
};
describe('перемещение в миллиметрах', () => {
	it('move_only_changes_the_draft', () => {
		const beforeGesture = structuredClone(original);
		expect(arrowStep('ArrowLeft', false)).toEqual({ dx: -0.5, dy: 0 });
		expect(arrowStep('ArrowDown', true)).toEqual({ dx: 0, dy: 1 });
		expect(arrowStep('Enter', false)).toBeNull();
		const left = success(move(code, -0.5, 0));
		expect(blockAt(left.model, left.path)?.print?.picture).toEqual({
			x_mm: 121,
			y_mm: 0,
			width_mm: 17
		});
		const row = success(move(cell(3, 44), 0, -0.5, true));
		const body = blockAt(row.model, row.path)!.body;
		expect(body.type === 'fields' && body.rows.map((r) => r.value)).toEqual([
			'3',
			'0',
			'1',
			'2',
			'4'
		]);
		const text = success(move(heading, 1.14, 0.88));
		expect(text.model.blocks[1]?.print).toMatchObject({
			left_mm: 1.21,
			right_mm: 0.11,
			before_mm: 0.9
		});
		expect(move(code, 1, 0)).toEqual({ ok: false, reason: 'outside' });
		expect(move(code, -4, 0)).toEqual({ ok: false, reason: 'overlap' });
		expect(original).toEqual(beforeGesture);
	});
	it('строка и целая таблица имеют разные цели, скрытые строки другого экземпляра не участвуют', () => {
		const item = cell(3, 44);
		expect(destinationFor(original, page, item, { dx: 0, dy: -4 }, false)).toMatchObject({
			type: 'row',
			index: 0
		});
		expect(destinationFor(original, page, item, { dx: 0, dy: 0.5 }, true)).toMatchObject({
			type: 'row',
			index: 4
		});
		const table = tableRegion(page, item);
		expect(table?.rect_mm).toEqual({ x: 152.5, y: 39, width: 138.5, height: 15 });
		const down = success(move(table!, 0, 1, true));
		expect(down.model.blocks[2]?.print?.before_mm).toBe(1);
		expect(down.model.blocks[2]?.body).toEqual(fields.body);
	});
	it('место вставки меняет порядок, сдвиг влево не съедает обводку', () => {
		const result = success(move(heading, 0, 17));
		expect(result.path).toEqual([2]);
		expect(result.model.blocks[1]).toEqual(fields);
		expect(success(move(heading, -1, 0)).model.blocks[1]?.print).toMatchObject({
			left_mm: 0.11,
			right_mm: 1.11
		});
		const next = success(move(heading, 0, 2)).model;
		const up = success(moveOnSheet(next, heading, { type: 'flow', index: 1, dx: 0, dy: -0.5 }));
		expect(up.model.blocks[1]?.print?.before_mm).toBe(1.5);
	});
	it('между участками меняет привязку один раз, сохраняя фильтр, ссылку и размер', () => {
		const selected = structuredClone(original);
		blockAt(selected, code.path)!.copies = 'client';
		const saved = success(
			moveOnSheet(selected, code, { type: 'picture', band: 3, x_mm: 8, y_mm: 6 })
		);
		expect(saved.path).toEqual([3, 1, 0]);
		expect(blockAt(saved.model, saved.path)).toEqual({
			...qr,
			copies: 'client',
			print: { ...plain, picture: { x_mm: 8, y_mm: 6, width_mm: 17 } }
		});
		expect(blockAt(saved.model, code.path)).toBeUndefined();
		const created = success(move(code, -20, 27.23));
		expect(created.path).toEqual([2, 1, 0]);
		expect(blockAt(created.model, created.path)?.print?.picture).toEqual({
			x_mm: 101.5,
			y_mm: 0,
			width_mm: 17
		});
		expect(flatten(created.model).filter((e) => e.block.body.type === 'qr')).toHaveLength(1);
		expect(created.model.blocks[2]?.body).toMatchObject({
			type: 'columns',
			columns: [[], [expect.anything()]]
		});
	});
	it('учитывает отступы участка, выравнивание рисунка в слоте и фильтры экземпляров', () => {
		const t = structuredClone(original);
		blockAt(t, code.path)!.print!.picture = { x_mm: 110, y_mm: 4, width_mm: 25 };
		const target = { ...code, rect_mm: { ...code.rect_mm, x: 270.5, y: 10 } };
		expect(destinationFor(t, page, target, { dx: 0.53, dy: 1.03 }, false)).toMatchObject({
			type: 'picture',
			x_mm: 110.5,
			y_mm: 5
		});
		t.blocks[0]!.print!.left_mm = 2;
		expect(moveOnSheet(t, target, { type: 'picture', band: 0, x_mm: 1, y_mm: 3 })).toEqual({
			ok: false,
			reason: 'outside'
		});
		blockAt(t, [0, 1, 0])!.copies = 'service';
		blockAt(t, target.path)!.copies = 'client';
		expect(moveOnSheet(t, target, { type: 'picture', band: 0, x_mm: 90, y_mm: 3 }).ok).toBe(true);
	});
	it('прежний штрихкод и QR при правом выравнивании смещаются влево без изменения исходника', () => {
		for (const image of [bars, qr]) {
			const legacy = structuredClone(image);
			delete legacy.print;
			if (legacy.body.type !== 'barcode' && legacy.body.type !== 'qr') throw Error();
			legacy.body.align = 'right';
			const t = { ...original, blocks: [{ ...band([legacy]), print: undefined }] };
			const target = { ...code, path: [0, 1, 0] };
			const result = success(
				moveOnSheet(t, target, destinationFor(t, page, target, { dx: -0.5, dy: 0 }, true))
			);
			expect(blockAt(result.model, result.path)?.print?.right_mm).toBe(0.5);
			expect(legacy.print).toBeUndefined();
		}
	});
	it('не перемещает внутренности пользовательского кода и не вкладывает колонки', () => {
		const target = { ...heading, part: 'block' as const };
		const model = { ...original, blocks: [band(), newBlock('typst_code')] };
		expect(moveOnSheet(model, target, { type: 'flow', index: 0, dx: 0, dy: 0 })).toEqual({
			ok: false,
			reason: 'unsupported'
		});
		expect(moveOnSheet(original, code, { type: 'picture', band: 1, x_mm: 0, y_mm: 0 })).toEqual({
			ok: false,
			reason: 'unsupported'
		});
	});
});

it('при высокой таблице вертикальный сдвиг сначала расходует верхний отступ', () => {
	const table = tableRegion(page, cell(0, 39))!;
	const t = structuredClone(original);
	t.blocks[2]!.print!.before_mm = 0.25;
	const next = success(
		moveOnSheet(t, table, destinationFor(t, page, table, { dx: 0, dy: -0.5 }, true))
	);
	expect(next.path).toEqual([2]);
	expect(next.model.blocks[2]?.print?.before_mm ?? 0).toBe(0);
});

it('целая строка и заголовок не перескакивают в соседнюю половину', () => {
	expect(move(cell(3, 44), -145, -5)).toEqual({ ok: false, reason: 'outside' });
	expect(move(heading, -140, 17)).toEqual({ ok: false, reason: 'outside' });
});

it('при переносе рисунка в участок своей роли соблюдаются фильтры родителей', () => {
	const t = structuredClone(original);
	t.blocks[0]!.copies = 'client';
	const result = success(
		moveOnSheet(t, code, { type: 'picture', band: 1, create: true, x_mm: 8, y_mm: 2 })
	);
	expect(result.model.blocks[1]?.copies).toBe('client');
	expect(blockAt(result.model, result.path)?.copies).toBe('both');
	expect(moveOnSheet(t, code, { type: 'picture', band: 3, x_mm: 8, y_mm: 2 })).toEqual({
		ok: false,
		reason: 'unsupported'
	});
});

it('горизонтальный шаг QR уже в сдвинутой сервером позиции сохраняет привязку к верху участка', () => {
	const problem = { ...page, issues: [{ path: code.path, code: 'overlap' as const }] };
	const target = { ...code, rect_mm: { ...code.rect_mm, y: 31 } };
	expect(destinationFor(original, problem, target, { dx: -0.5, dy: 0 }, true)).toMatchObject({
		type: 'picture',
		band: 0,
		x_mm: 121,
		y_mm: 0
	});
});

it('несколько одинаковых движений не меняют исходную модель после возврата к началу', () => {
	const result = success(move(heading, 0, 0));
	expect(result.model).toEqual(original);
	const shifted = success(move(heading, 0, 0.5));
	const back = success(
		moveOnSheet(shifted.model, heading, { type: 'flow', index: 1, dx: 0, dy: -0.5 })
	);
	expect(back.model).toEqual(original);
});

it('вставка у нижней границы таблицы не резервирует её высоту повторно', () => {
	const tall = {
		...page,
		regions: [
			...page.regions,
			cell(4, 99),
			{ ...heading, path: [3], rect_mm: { ...heading.rect_mm, y: 105 } }
		]
	};
	const model = { ...original, blocks: [...original.blocks.slice(0, 3), newBlock('text')] };
	const delta = { dx: -5, dy: 90.2 };
	const dest = destinationFor(model, tall, code, delta, false);
	expect(dest).toMatchObject({ type: 'picture', band: 3, create: true, x_mm: 116.5, y_mm: 0 });
	const result = success(moveOnSheet(model, code, dest));
	expect(result.model.blocks[2]).toEqual(fields);
	const guides = guideFor(tall, { target: code, delta, destination: dest, invalid: false });
	expect(guides[0]?.line?.y).toBe(105);
	expect(guides[0]?.rect.y).toBe(105);
});

it('при попадании в существующий участок верх рисунка остаётся в этом участке', () => {
	const t = structuredClone(original);
	t.blocks[3] = band([
		{ ...bars, print: { ...plain, picture: { x_mm: 0, y_mm: 0, width_mm: 40 } } }
	]);
	const dest = { ...code, path: [3, 1, 0], rect_mm: { x: 152.5, y: 55, width: 38, height: 15 } };
	const map = { ...page, regions: [...page.regions, dest] };
	const next = destinationFor(t, map, code, { dx: -8.3, dy: 44.5 }, false);
	expect(next).toMatchObject({ type: 'picture', band: 3, x_mm: 113.2, y_mm: 0 });
	expect(success(moveOnSheet(t, code, next)).path).toEqual([3, 1, 1]);
});

it('стрелки пересекают разрыв таблицы, считая продолжение строки один раз и только на своей копии', () => {
	const first = { ...page, regions: [cell(0, 192), { ...cell(2, 193), role: 'service' as const }] };
	const second = { ...page, regions: [cell(3, 6), cell(4, 17)] };
	const third = { ...page, regions: [cell(4, 6)] };
	const pages = [first, second, third];
	const from = cell(3, 6);
	expect(destinationFor(original, second, from, { dx: 0, dy: -0.5 }, true, -1, pages)).toEqual({
		type: 'row',
		index: 0
	});
	expect(destinationFor(original, first, cell(0, 192), { dx: 0, dy: 1 }, true, 2, pages)).toEqual({
		type: 'row',
		index: 4
	});
	expect(destinationFor(original, third, cell(4, 6), { dx: 0, dy: -0.5 }, true, -1, pages)).toEqual(
		{
			type: 'row',
			index: 3
		}
	);
});
