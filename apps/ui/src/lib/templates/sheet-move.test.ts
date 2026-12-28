// @vitest-environment node
import { describe, expect, it } from 'vitest';
import type { Block } from '$api/Block';
import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import type { Template } from '$api/Template';
import { newBlock } from './defaults.js';
import { blockAt, flatten } from './ops.js';
import { sheetBounds, moveMessage } from './sheet-bounds.js';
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
	it.each([
		['issue_act', 'one_per_page', 'service', true],
		['warranty_intake_act', 'one_per_page', 'client', true],
		['warranty_issue_act', 'one_per_page', 'service', true],
		['intake_act', 'one_per_page', 'service', false],
		['issue_act', 'one_per_page', 'both', false],
		['issue_act', 'two_across', 'service', false],
		['issue_act', 'two_per_a4', 'client', false],
		['issue_act', 'sheet_per_copy', 'service', false]
	] as const)('QR поверх штрихкода · %s · %s · %s', (kind, layout, copies, allowed) => {
		const model: Template = {
			...original,
			kind,
			layout,
			blocks: [band([{ ...bars, copies }, qr])]
		};
		const result = moveOnSheet(model, code, { type: 'picture', band: 0, x_mm: 117.5, y_mm: 0 });
		if (allowed)
			expect(blockAt(success(result).model, code.path)?.print?.picture?.x_mm).toBe(117.5);
		else expect(result).toEqual({ ok: false, reason: 'overlap' });
	});
	it('место логотипа защищено и при отсутствии картинки на одиночном листе', () => {
		const logo: Block = {
			...newBlock('logo'),
			print: { ...plain, picture: { x_mm: 0, y_mm: 0, width_mm: 20 } }
		};
		const model: Template = { ...original, layout: 'one_per_page', blocks: [band([logo, qr])] };
		expect(moveOnSheet(model, code, { type: 'picture', band: 0, x_mm: 5, y_mm: 0 })).toEqual({
			ok: false,
			reason: 'overlap'
		});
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
	expect(destinationFor(original, second, from, { dx: 0, dy: -0.5 }, true, [-0.5], pages)).toEqual({
		type: 'row',
		index: 0
	});
	expect(
		destinationFor(original, first, cell(0, 192), { dx: 0, dy: 1 }, true, [0.5, 0.5], pages)
	).toEqual({
		type: 'row',
		index: 4
	});
	expect(
		destinationFor(original, third, cell(4, 6), { dx: 0, dy: -0.5 }, true, [-0.5], pages)
	).toEqual({
		type: 'row',
		index: 3
	});
});

it.each([
	[0.5, [-0.5, -0.5], 0, 0],
	[1, [-1, -0.5], 0, 0],
	[1, [-0.5, -1], 1, 0],
	[0.25, [-0.5, -1], 0, 0],
	[0.5, [-0.5, -0.5, 1], 0, 1]
] as const)(
	'серия при отступе %s с шагами %j даёт тот же результат, что отдельные шаги',
	(before, steps, index, after) => {
		const model = structuredClone(original);
		model.blocks[1]!.print!.before_mm = before;
		const delta = { dx: 0, dy: steps.reduce((n: number, d) => n + d, 0) };
		const dest = destinationFor(model, page, heading, delta, true, steps);
		const moved = success(moveOnSheet(model, heading, dest));
		expect(moved.path).toEqual([index]);
		expect(moved.model.blocks[index]?.print?.before_mm ?? 0).toBe(after);
	}
);

it('при подъёме выше соседа мышью полностью расходует даже дробный отступ', () => {
	const model = structuredClone(original);
	model.blocks[1]!.print!.before_mm = 0.25;
	const dest = destinationFor(model, page, heading, { dx: 0, dy: -14 }, false);
	const moved = success(moveOnSheet(model, heading, dest));
	expect(moved.path).toEqual([0]);
	expect(moved.model.blocks[0]?.print?.before_mm ?? 0).toBe(0);
});

it('защитные штрихи, цифры и подпись QR занимают место даже при скрытой картинке', () => {
	const place = (model: Template, y_mm: number) =>
		moveOnSheet(model, code, { type: 'picture', band: 0, x_mm: 116.5, y_mm });
	expect(place(original, 13)).toEqual({ ok: false, reason: 'overlap' });
	expect(place(original, 15.9)).toEqual({ ok: false, reason: 'overlap' });
	expect(place(original, 16).ok).toBe(true);
	const t = structuredClone(original);
	const b = blockAt(t, [0, 1, 0])!.body;
	if (b.type !== 'barcode') throw Error();
	b.digits = false;
	expect(place(t, 13)).toEqual({ ok: false, reason: 'overlap' });
	expect(place(t, 13.7).ok).toBe(true);
	const q = blockAt(t, code.path)!.body;
	if (q.type !== 'qr') throw Error();
	q.caption = 'Подпись';
	const at = { ...code, path: [0, 1, 0], rect_mm: { x: 231, y: 6, width: 38, height: 13.6 } };
	expect(moveOnSheet(t, at, { type: 'picture', band: 0, x_mm: 90, y_mm: 20 })).toEqual({
		ok: false,
		reason: 'overlap'
	});
	expect(moveOnSheet(t, at, { type: 'picture', band: 0, x_mm: 90, y_mm: 20.3 }).ok).toBe(true);
});
it('ограничивает QR шириной слота как у подвижного рисунка, так и у соседа', () => {
	const t = structuredClone(original);
	const q = blockAt(t, code.path)!.body;
	if (q.type !== 'qr') throw Error();
	q.size_mm = 40;
	const logo: Block = {
		...newBlock('logo'),
		body: { type: 'logo', width_mm: 17, height_mm: 17, align: 'left' },
		print: { ...plain, picture: { x_mm: 121.5, y_mm: 25, width_mm: 17 } }
	};
	const list = t.blocks[0]!.body;
	if (list.type !== 'columns') throw Error();
	list.columns[1]![0] = logo;
	expect(moveOnSheet(t, code, { type: 'picture', band: 0, x_mm: 121, y_mm: 0 }).ok).toBe(true);
	expect(
		moveOnSheet(t, { ...code, path: [0, 1, 0] }, { type: 'picture', band: 0, x_mm: 121, y_mm: 25 })
			.ok
	).toBe(true);
});
it('вертикальное движение не округляет неизменную горизонтальную координату у границы', () => {
	const t = structuredClone(original);
	blockAt(t, code.path)!.print!.picture = { x_mm: 121.475, y_mm: 0, width_mm: 17.025 };
	const dest = destinationFor(t, page, code, { dx: 0, dy: 0.5 }, true);
	const moved = success(moveOnSheet(t, code, dest));
	expect(blockAt(moved.model, code.path)?.print?.picture).toEqual({
		x_mm: 121.475,
		y_mm: 0.5,
		width_mm: 17.025
	});
});

it('временный участок до исходного места удаляется при возврате, пользовательские участки не исчезают', () => {
	const start = structuredClone(original);
	start.blocks.unshift(band());
	const first = { ...code, path: [1, 1, 1] };
	const moved = success(
		moveOnSheet(start, first, { type: 'picture', band: 1, create: true, x_mm: 12, y_mm: 0 })
	);
	expect(moved.path).toEqual([1, 1, 0]);
	const temp = { ...code, path: [...moved.path] };
	const back = success(
		moveOnSheet(moved.model, temp, {
			type: 'picture',
			band: 2,
			x_mm: 121.5,
			y_mm: 0,
			temporaryBand: 1
		})
	);
	expect(back.path).toEqual(first.path);
	expect(back.model).toEqual(start);
	const other = success(
		moveOnSheet(moved.model, temp, {
			type: 'picture',
			band: 4,
			create: true,
			x_mm: 10,
			y_mm: 1,
			temporaryBand: 1
		})
	);
	expect(other.path).toEqual([3, 1, 0]);
	expect(other.model.blocks).toHaveLength(start.blocks.length + 1);
	expect(other.model.blocks.at(-1)).toEqual(start.blocks.at(-1));
	const preexisting = success(
		moveOnSheet(moved.model, temp, { type: 'picture', band: 2, x_mm: 121.5, y_mm: 0 })
	);
	expect(preexisting.model.blocks).toHaveLength(moved.model.blocks.length);
});

it('возврат первого из двух рисунков восстанавливает его исходный индекс и всю модель', () => {
	const path = [0, 1, 0];
	const target = { ...code, path, rect_mm: { x: 231, y: 6, width: 38, height: 16 } };
	const away = success(
		moveOnSheet(original, target, { type: 'picture', band: 0, create: true, x_mm: 8, y_mm: 2 })
	);
	const back = success(
		moveOnSheet(
			away.model,
			{ ...target, path: [...away.path] },
			{
				type: 'picture',
				band: 1,
				x_mm: 78.5,
				y_mm: 0,
				origin: path,
				temporaryBand: 0
			}
		)
	);
	expect(back.path).toEqual(path);
	expect(back.model).toEqual(original);
});

it('обратный шаг восстанавливает отсутствие, пустой print и явные нули после смены карты', () => {
	for (const print of [undefined, plain, { ...plain, before_mm: 0, left_mm: 0, right_mm: 0 }]) {
		const block = newBlock('text');
		if (print) block.print = print;
		const template = { ...original, blocks: [block] };
		const target = { ...heading, path: [0] };
		for (const [dx, dy] of [
			[0, 0.5],
			[0.5, 0],
			[-0.5, 0]
		] as const) {
			const step = success(
				moveOnSheet(template, target, { type: 'flow', index: 0, dx, dy }, block)
			);
			const back = success(
				moveOnSheet(step.model, target, { type: 'flow', index: 0, dx: -dx, dy: -dy }, block)
			);
			expect.soft(back.model).toStrictEqual(template);
		}
	}
});

it('обратная стрелка восстанавливает пользовательские отступы рамки и сетки с обеих сторон', () => {
	for (const source of [title, fields]) {
		for (const [left_mm, right_mm] of [
			[0, 0],
			[1.25, 0],
			[1.25, 1.25],
			[0.23, 1.12]
		] as const) {
			const block = { ...source, print: { ...plain, left_mm, right_mm } };
			const template = { ...original, blocks: [block] };
			const target = { ...heading, path: [0] };
			for (const dx of [0.5, -0.5]) {
				const step = success(
					moveOnSheet(template, target, { type: 'flow', index: 0, dx, dy: 0 }, block)
				);
				const back = success(
					moveOnSheet(step.model, target, { type: 'flow', index: 0, dx: -dx, dy: 0 }, block)
				);
				expect.soft(back.model).toStrictEqual(template);
			}
		}
	}
});

describe('шапка с обычными колонками', () => {
	const barcode: Block = {
		copies: 'both',
		body: {
			type: 'barcode',
			height_mm: 12,
			digits: true,
			stretch: false,
			fill: false,
			align: 'right'
		}
	};
	const old: Template = {
		...original,
		blocks: [
			{
				copies: 'both',
				body: {
					type: 'columns',
					columns: [[newBlock('text')], [barcode, newBlock('copy_label')]],
					gap_mm: 6
				}
			}
		]
	};
	const at: EditorRegion = {
		...code,
		path: [0, 1, 0],
		role: 'service',
		rect_mm: { x: 106, y: 6, width: 38.5, height: 16.2 }
	};
	const map = {
		...page,
		regions: [at, { ...at, role: 'client' as const, rect_mm: { ...at.rect_mm, x: 252.5 } }]
	};
	function shift(dx: number, dy: number) {
		const dest = destinationFor(old, map, at, { dx, dy }, false);
		return moveOnSheet(old, at, dest);
	}
	it('границы следуют за печатной копией, а не только за названием роли', () => {
		const bounds = sheetBounds(old, map, at.path);
		expect(bounds.map((b) => b.rect)).toEqual([
			{ x: 6, y: 6, width: 138.5, height: 204 },
			{ x: 152.5, y: 6, width: 138.5, height: 204 }
		]);
		expect(bounds[0]?.columns[1]).toEqual({ x: 78.25, y: 6, width: 66.25, height: 16.2 });
		expect(bounds[1]?.columns[1]?.x).toBe(224.75);
		const alone = { ...page, regions: [{ ...at, role: 'client' as const }] };
		expect(sheetBounds(old, alone, at.path).map((b) => b.rect.x)).toEqual([6]);
		expect(sheetBounds({ ...old, layout: 'sheet_per_copy' }, alone)[0]?.rect.width).toBe(285);
		expect(
			sheetBounds(
				{ ...old, layout: 'two_per_a4', page: { ...old.page, landscape: false } },
				{
					...page,
					width_mm: 210,
					height_mm: 297,
					regions: [at, { ...at, role: 'client', rect_mm: { ...at.rect_mm, y: 155.5 } }]
				}
			).map((b) => b.rect.y)
		).toEqual([6, 155.5]);
	});
	it('подсказка сообщает точное смещение и номер колонки, включая вторую копию', () => {
		expect(moveMessage(old, map, at, { dx: 0, dy: -0.8 }, 'outside')).toContain(
			'Опустите на 0,8 мм'
		);
		for (const r of map.regions) {
			const both = moveMessage(old, map, r, { dx: -50.5, dy: -0.8 }, 'outside');
			expect(both).toContain('Опустите на 0,8 мм');
			expect(both).toContain('колонке 2');
			expect(moveMessage(old, map, r, { dx: -50.5, dy: 0 }, 'column')).toContain(
				'Штрихкод не помещается в колонке 2'
			);
		}
	});
	it.each([
		['text', 'text'],
		['copy_label', 'block'],
		['pattern', 'graphic']
	] as const)('рамка за верхним полем отклоняется, даже когда курсор внутри · %s', (type, part) => {
		const model = structuredClone(old);
		const parent = model.blocks[0]!.body;
		if (parent.type !== 'columns') throw Error();
		parent.columns[0] = [newBlock(type)];
		const target: EditorRegion = {
			...at,
			part,
			path: [0, 0, 0],
			rect_mm: { x: 6, y: 6, width: 50, height: 5 }
		};
		const sheet = { ...map, regions: [target, at] };
		const delta = { dx: 0, dy: -0.8, point: { x: 31, y: 7.7 } };
		const destination = destinationFor(model, sheet, target, delta, false);
		expect(moveOnSheet(model, target, destination)).toEqual({ ok: false, reason: 'outside' });
		expect(moveMessage(model, sheet, target, delta, 'outside')).toContain('Опустите на 0,8 мм');
	});
	it('верх первой колонки учитывается и при движении за более низкий текст другой копии', () => {
		const first: EditorRegion = {
			...at,
			part: 'text',
			path: [0, 0, 0],
			rect_mm: { x: 6, y: 6, width: 55, height: 5 }
		};
		const second: EditorRegion = {
			...first,
			role: 'client',
			rect_mm: { ...first.rect_mm, x: 152.5, y: 13 }
		};
		const sheet = { ...map, regions: [first, second] };
		const delta = { dx: 0, dy: -0.8 };
		const destination = destinationFor(old, sheet, second, delta, false);
		expect(moveOnSheet(old, second, destination)).toEqual({ ok: false, reason: 'outside' });
		expect(moveMessage(old, sheet, second, delta, 'outside')).toContain('Опустите на 0,8 мм');
	});
	it('при перестановке текста проверяет место вставки, даже если его рамка выходит выше листа', () => {
		const model = { ...old, blocks: [newBlock('text'), newBlock('text')] };
		const first = {
			...heading,
			role: 'service' as const,
			path: [0],
			rect_mm: { x: 6, y: 6, width: 100, height: 5 }
		};
		const second = { ...first, path: [1], rect_mm: { x: 6, y: 11, width: 100, height: 10 } };
		const sheet = { ...map, regions: [first, second] };
		const delta = { dx: 0, dy: -8, point: { x: 56, y: 8 } };
		const destination = destinationFor(model, sheet, second, delta, false);
		expect(success(moveOnSheet(model, second, destination)).path).toEqual([0]);
	});
	it('выход вверх на 0,8 мм в обычной шапке определяет как выход за поле', () => {
		expect(shift(-50.5, -0.8)).toEqual({ ok: false, reason: 'outside' });
	});
	it('при разной высоте шапок проверяет обе копии и округляет как движение при масштабе 125 %', () => {
		const other = { ...map.regions[1]!, rect_mm: { ...map.regions[1]!.rect_mm, y: 12 } };
		const different = { ...map, regions: [at, other] };
		const delta = { dx: -1, dy: -0.8467 };
		for (const r of different.regions) {
			expect(moveOnSheet(old, r, destinationFor(old, different, r, delta, false))).toEqual({
				ok: false,
				reason: 'outside'
			});
			expect(moveMessage(old, different, r, delta, 'outside')).toContain('Опустите на 0,8 мм');
		}
		const first = { ...map, regions: [at] },
			second = { ...map, regions: [other] };
		expect(
			moveOnSheet(old, other, destinationFor(old, second, other, delta, false, [], [first, second]))
		).toEqual({ ok: false, reason: 'outside' });
	});
	it('за границей колонки нельзя ставить код, а у самого края можно', () => {
		expect(shift(-50.5, 0)).toEqual({ ok: false, reason: 'column' });
		expect(shift(-27.8, 0)).toEqual({ ok: false, reason: 'column' });
		expect(shift(-27.7, 0).ok).toBe(true);
		expect(shift(-1, 0).ok).toBe(true);
		expect(shift(0.5, 0)).toEqual({ ok: false, reason: 'outside' });
		expect(barcode.print).toBeUndefined();
	});
});

it('нижняя копия с единственным видимым рисунком не требует меток верхней копии', () => {
	const model: Template = {
		...original,
		layout: 'two_per_a4',
		page: { ...original.page, landscape: false },
		blocks: [band([{ ...qr, copies: 'client' }])]
	};
	const target = { ...code, path: [0, 1, 0], rect_mm: { ...code.rect_mm, x: 127.5, y: 155.5 } };
	const alone = { ...page, width_mm: 210, height_mm: 297, regions: [target] };
	expect(sheetBounds(model, alone)[0]?.rect.y).toBe(155.5);
	expect(
		moveOnSheet(model, target, destinationFor(model, alone, target, { dx: -0.5, dy: 0 }, true)).ok
	).toBe(true);
	const split = { ...alone, regions: [{ ...target, rect_mm: { ...target.rect_mm, y: 6 } }] };
	expect(sheetBounds(model, split)[0]?.rect.y).toBe(6);
});

it('подсказка и рамка охватывают полное место штрихкода с полями и учитывают ширину участка', () => {
	const at = { ...code, path: [0, 1, 0], rect_mm: { x: 233, y: 6, width: 36, height: 16 } };
	const model = { ...original, blocks: [band([bars])] };
	const map = { ...page, regions: [at] };
	const delta = { dx: 23, dy: 0 };
	const destination = destinationFor(model, map, at, delta, false);
	expect(moveOnSheet(model, at, destination)).toEqual({ ok: false, reason: 'outside' });
	expect(moveMessage(model, map, at, delta, 'outside')).toContain('влево на 3 мм');
	expect(
		guideFor(map, { target: at, delta, destination, invalid: true }, model)[0]?.rect
	).toMatchObject({ x: 254, width: 40 });
	model.blocks[0]!.print!.right_mm = 1.5;
	expect(moveMessage(model, map, at, { dx: 21.02, dy: 0 }, 'outside')).toContain('влево на 2,5 мм');
});

it('пока мышь движется, охраняет поле видимого QR-кода только на общей копии', () => {
	const neighbour: EditorRegion = {
		...code,
		path: [0, 1, 0],
		rect_mm: { x: 231, y: 6, width: 38, height: 16.2 }
	};
	const place = (x_mm: number, regions: EditorRegion[]) =>
		moveOnSheet(original, code, { type: 'picture', band: 0, x_mm, y_mm: 0 }, undefined, [
			{ ...page, regions }
		]);
	expect(place(120, [code, neighbour])).toEqual({ ok: false, reason: 'quiet' });
	expect(place(120.2, [code, neighbour]).ok).toBe(true);
	expect(place(120, [code, { ...neighbour, role: 'service' }]).ok).toBe(true);
	expect(place(120, [code]).ok).toBe(true);
	const fromBars = moveOnSheet(
		original,
		neighbour,
		{ type: 'picture', band: 0, x_mm: 80, y_mm: 0 },
		undefined,
		[{ ...page, regions: [code, neighbour] }]
	);
	expect(fromBars).toEqual({ ok: false, reason: 'quiet' });
});
