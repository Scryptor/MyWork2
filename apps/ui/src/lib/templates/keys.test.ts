// @vitest-environment node
import { describe, expect, it } from 'vitest';
import type { Block } from '$api/Block';
import type { Template } from '$api/Template';
import { createBlockKeys } from './keys.js';
import { insertBlock, moveBlock, removeBlock, reorder, replaceBlock } from './ops.js';

const text = (s: string): Block => ({
	copies: 'both',
	body: {
		type: 'text',
		text: s,
		size_pt: null,
		bold: false,
		align: 'left',
		one_line: false,
		frame: false,
		numbered: false
	}
});
const columns: Block = {
	copies: 'both',
	body: { type: 'columns', gap_mm: 4, columns: [[text('а'), text('б')], [text('в')]] }
};
const T: Template = {
	kind: 'warranty_intake_act',
	page: { size: 'a4', landscape: false, margins_mm: { top: 10, right: 10, bottom: 10, left: 10 } },
	layout: 'two_per_a4',
	font_size_pt: 9,
	blocks: [text('Шапка'), columns, text('Подвал')]
};

describe('createBlockKeys', () => {
	it('вставка и удаление меняют только затронутые ключи, в том числе в колонке', () => {
		const keys = createBlockKeys();
		const initial = keys.of(T);
		const added = insertBlock(T, [2], columns);
		keys.inserted(T, added, [2]);
		const copy = keys.of(added);
		expect(copy.top.toSpliced(2, 1)).toEqual(initial.top);
		expect(copy.columns.toSpliced(2, 1)).toEqual(initial.columns);
		const all = [...copy.top, ...copy.columns.flatMap((c) => c?.flat() ?? [])];
		expect(new Set(all).size).toBe(10);
		const inner = insertBlock(added, [1, 0, 1], text('середина'));
		keys.inserted(added, inner, [1, 0, 1]);
		const expanded = keys.of(inner);
		expect(expanded.top).toEqual(copy.top);
		expect(expanded.columns[1]?.[0]?.toSpliced(1, 1)).toEqual(initial.columns[1]?.[0]);
		const without = removeBlock(inner, [1, 0, 1]);
		keys.removed(inner, without, [1, 0, 1]);
		expect(keys.of(without)).toEqual(copy);
		const plain = removeBlock(without, [2]);
		keys.removed(without, plain, [2]);
		expect(keys.of(plain)).toEqual(initial);
	});
	it('gives every row its own key, and the same template the same keys', () => {
		const keys = createBlockKeys();
		const k = keys.of(T);
		const all = [...k.top, ...k.columns.flatMap((c) => c?.flat() ?? [])];
		expect(new Set(all).size).toBe(6);
		expect(k.columns[0]).toBeNull();
		expect(keys.of(T)).toBe(k);
	});

	it('an edit in place keeps the keys; a new block makes new ones', () => {
		const keys = createBlockKeys();
		const k = keys.of(T);
		expect(keys.of(replaceBlock(T, [0], text('Новая шапка')))).toEqual(k);
		const added = keys.of(insertBlock(T, [1], text('Ещё')));
		expect(added.top).toHaveLength(4);
		expect(added.top.some((key) => k.top.includes(key))).toBe(false);
	});

	it('a reorder takes the keys along, the columns of a moved columns block too; undo brings back its own', () => {
		const keys = createBlockKeys();
		const k = keys.of(T);
		const order = [k.top[1]!, k.top[0]!, k.top[2]!];
		const moved = reorder(T, [], [1, 0, 2]);
		keys.reordered(T, moved, [], order);
		expect(keys.of(moved)).toEqual({ top: order, columns: [k.columns[1], null, null] });

		const inColumn = reorder(moved, [0, 0], [1, 0]);
		const col = k.columns[1]![0]!;
		keys.reordered(moved, inColumn, [0, 0], [col[1]!, col[0]!]);
		expect(keys.of(inColumn).columns[0]).toEqual([[col[1], col[0]], k.columns[1]![1]]);
		// An undo shows the template before: its keys are the ones it had.
		expect(keys.of(T)).toBe(k);
	});

	it('a move in a list of the same length takes the key along with the block', () => {
		const keys = createBlockKeys();
		const k = keys.of(T);
		const moved = moveBlock(T, [0], [2]);
		keys.moved(T, moved, [0], [2]);
		expect(keys.of(moved).top).toEqual([k.top[1], k.top[2], k.top[0]]);
		expect(keys.of(moved).columns).toEqual([k.columns[1], null, null]);
	});

	it('a block moved into a column and out again keeps its key, and so do the others', () => {
		const keys = createBlockKeys();
		const k = keys.of(T);
		const into = moveBlock(T, [2], [1, 1, 1]);
		keys.moved(T, into, [2], [1, 1, 1]);
		const after = keys.of(into);
		expect(after.top).toEqual([k.top[0], k.top[1]]);
		expect(after.columns[1]).toEqual([k.columns[1]![0], [k.columns[1]![1]![0], k.top[2]]]);
		const out = moveBlock(into, [1, 1, 1], [2]);
		keys.moved(into, out, [1, 1, 1], [2]);
		expect(keys.of(out).top).toEqual(k.top);
		expect(keys.of(out).columns).toEqual(k.columns);
	});
});

it('рисунок сохраняет ключ при переносе с листа в новый участок и обратно', () => {
	const keys = createBlockKeys();
	const band = structuredClone(columns);
	if (band.body.type !== 'columns') throw Error();
	band.body.columns = [[], []];
	band.print = { band: true, keep_next: false };
	const source = structuredClone(band);
	if (source.body.type !== 'columns') throw Error();
	source.body.columns = [
		[text('Фирма')],
		[
			{
				copies: 'both',
				body: { type: 'logo', width_mm: 17, height_mm: 17, align: 'left' },
				print: { band: false, keep_next: false, picture: { x_mm: 0, y_mm: 0, width_mm: 17 } }
			}
		]
	];
	const initial = replaceBlock(T, [1], source);
	const original = keys.of(initial);
	const expanded = insertBlock(initial, [1], band);
	const moved = moveBlock(expanded, [2, 1, 0], [1, 1, 0]);
	keys.moved(initial, moved, [1, 1, 0], [1, 1, 0]);
	const after = keys.of(moved);
	expect(after.top.toSpliced(1, 1)).toEqual(original.top);
	expect(after.columns[1]?.[1]).toEqual(original.columns[1]?.[1]);
	expect(after.columns[2]?.[0]).toEqual(original.columns[1]?.[0]);
	expect(after.columns[2]?.[1]).toEqual([]);
	expect(keys.of(initial)).toEqual(original);
});

it('при удалении временного участка ключи остальных блоков и самого рисунка сохраняются', () => {
	const keys = createBlockKeys();
	const image: Block = {
		copies: 'both',
		body: { type: 'logo', width_mm: 17, height_mm: 17, align: 'left' },
		print: { band: false, keep_next: false, picture: { x_mm: 0, y_mm: 0, width_mm: 17 } }
	};
	const band = (images: Block[]): Block => ({
		copies: 'both',
		body: { type: 'columns', columns: [[], images], gap_mm: 2 },
		print: { band: true, keep_next: false }
	});
	const before = { ...T, blocks: [band([]), band([image]), text('Акт'), band([])] };
	const original = keys.of(before);
	const back = { ...T, blocks: [band([]), text('Акт'), band([image])] };
	keys.moved(before, back, [1, 1, 0], [2, 1, 0], true);
	const result = keys.of(back);
	expect(result.top).toEqual(original.top.toSpliced(1, 1));
	expect(result.columns[2]?.[1]).toEqual(original.columns[1]?.[1]);
	expect(result.columns[0]).toEqual(original.columns[0]);
});
