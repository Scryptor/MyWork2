// @vitest-environment node
import { expect, it } from 'vitest';
import type { Block } from '$api/Block';
import type { DocumentField } from '$api/DocumentField';
import type { EditorRegion } from '$api/EditorRegion';
import type { Template } from '$api/Template';
import type { TermsPart } from '$api/TermsPart';
import { recoverText, replaceText, resolveText } from './sheet-text.js';

const fields: DocumentField[] = [
	{ key: 'firm.intake_terms', placeholder: 'фирма.договор_приёма', label: 'Приём' },
	{ key: 'firm.issue_terms', placeholder: 'фирма.договор_выдачи', label: 'Выдача' },
	{ key: 'client.name', placeholder: 'клиент.фио', label: 'ФИО' }
];
const intake = '{фирма.договор_приёма}';
const issue = '{фирма.договор_выдачи}';
const model = (...blocks: Block[]): Template => ({
	kind: 'intake_act',
	page: { size: 'a4', landscape: true, margins_mm: { left: 6, right: 6, top: 6, bottom: 0 } },
	layout: 'two_across',
	font_size_pt: 8,
	blocks
});
const region = (
	path: number[],
	part: EditorRegion['part'] = 'text',
	row: number | null = null
): EditorRegion => ({
	path,
	part,
	row,
	role: 'client',
	rect_mm: { x: 160, y: 120, width: 25, height: 8 }
});
function text(value: string, terms?: TermsPart): Block {
	return {
		copies: 'both',
		body: {
			type: 'text',
			text: value,
			bold: true,
			size_pt: 9,
			align: 'left',
			one_line: false,
			frame: false,
			numbered: false
		},
		...(terms && { print: { band: false, keep_next: true, before_mm: 0.6, terms } })
	};
}

it('inline_edit_uses_source', () => {
	const row = { label: 'Название', value: '{клиент.фио}', hide_if_empty: false, bold: true };
	const originalRows = [
		{ ...row, value: '', hide_if_empty: true },
		row,
		row,
		{ ...row, value: issue }
	];
	const table: Block = { copies: 'both', body: { type: 'fields', grid: true, rows: originalRows } };
	const template = model(
		table,
		text('  ' + issue + '\n'),
		text('Клиент ' + intake + ' / ' + issue),
		{
			copies: 'both',
			body: {
				type: 'columns',
				gap_mm: 6,
				columns: [
					[],
					[{ copies: 'client', body: { type: 'signatures', left: 'Подпись', right: 'Подпись' } }]
				]
			}
		}
	);
	const valueTarget = resolveText(template, region([0], 'value', 2), fields)!;
	expect(valueTarget.source).toBe('{клиент.фио}');
	expect(valueTarget.hasFields).toBe(true);
	const cell = resolveText(template, region([0], 'value', 3), fields)!;
	expect(cell.mode).toBe('template');
	expect(cell.groups).toEqual(['issue']);
	const single = resolveText(template, region([1]), fields)!;
	expect(single.mode).toBe('terms');
	expect(single.group).toBe('issue');
	expect(single.source).toBe('  ' + issue + '\n');
	const mixed = resolveText(template, region([2]), fields)!;
	expect(mixed.mode).toBe('template');
	expect(mixed.groups).toEqual(['intake', 'issue']);
	const edited = replaceText(
		template,
		resolveText(template, region([0], 'label', 2), fields)!,
		'Комплект'
	);
	const body = edited.blocks[0]!.body;
	if (body.type !== 'fields') throw new Error('Потеряна таблица');
	const editedRows = body.rows;
	expect(editedRows[2]?.label).toBe('Комплект');
	expect(editedRows[2]?.value).toBe(originalRows[2]?.value);
	expect(editedRows[1]).toEqual(row);
	expect(originalRows[2]?.label).toBe('Название');
	const right = resolveText(template, region([3, 1, 0], 'signature_right'), fields)!;
	expect(replaceText(template, right, 'Владелец').blocks[3]!.body).toMatchObject({
		columns: [
			[],
			[{ copies: 'client', body: { type: 'signatures', left: 'Подпись', right: 'Владелец' } }]
		]
	});
});

it('использует реестр и правила подстановок сервера только там, где они поддерживаются', () => {
	const template = model(
		text(' { ФиРма.ДоГоВоР_ПРИЕМА } '),
		text('{' + issue + '}'),
		text(issue + issue),
		text('{другое}'),
		{ copies: 'both', body: { type: 'signatures', left: issue, right: intake } },
		{
			copies: 'both',
			body: {
				type: 'fields',
				rows: [{ label: intake, value: issue, hide_if_empty: false, bold: false }],
				grid: true
			}
		},
		{ copies: 'both', body: { type: 'typst_code', code: issue } }
	);
	expect(resolveText(template, region([0]), fields)).toMatchObject({
		mode: 'terms',
		group: 'intake'
	});
	expect(resolveText(template, region([0]), [])).toMatchObject({ mode: 'template', groups: [] });
	for (const i of [1, 2])
		expect(resolveText(template, region([i]), fields)).toMatchObject({
			mode: 'template',
			groups: ['issue']
		});
	expect(
		resolveText(template, region([3]), [
			{ key: 'firm.issue_terms', placeholder: 'другое', label: 'Другое' }
		])
	).toMatchObject({ mode: 'terms', group: 'issue' });
	expect(resolveText(template, region([4], 'signature_left'), fields)).toMatchObject({
		mode: 'template',
		groups: ['issue']
	});
	expect(resolveText(template, region([5], 'label', 0), fields)).toMatchObject({
		mode: 'template',
		groups: [],
		hasFields: false
	});
	for (const bad of [
		region([0], 'text', 1),
		region([4]),
		region([5], 'value', 1),
		region([5], 'value'),
		region([6], 'block'),
		region([7])
	])
		expect(resolveText(template, bad, fields)).toBeNull();
});

const terms = (part: TermsPart['part'], source: string, group: TermsPart['group'] = 'intake') =>
	text(source, { part, group });
it('посимвольная правка тела связывает только его группу независимо от перестановки и колонок', () => {
	const template = model(
		terms('consent', 'Моя приписка'),
		terms('body', issue, 'issue'),
		{
			copies: 'both',
			body: { type: 'columns', gap_mm: 3, columns: [[terms('body', intake)], []] }
		},
		terms('heading', 'Мой заголовок'),
		text(intake)
	);
	const target = resolveText(template, region([2, 0, 0]), fields)!;
	const detach = replaceText(template, target, 'Другое ' + issue + ' ' + intake);
	for (const i of [0, 3])
		expect(detach.blocks[i]!.print).toEqual({ band: false, keep_next: true, before_mm: 0.6 });
	const column = detach.blocks[2]!.body;
	if (column.type !== 'columns') throw new Error('Потеряна колонка');
	expect(column.columns[0]![0]!.print?.terms).toBeUndefined();
	let changed = detach;
	for (let i = 0; i <= issue.length; i++) changed = replaceText(changed, target, issue.slice(0, i));
	expect(changed).toEqual(
		model(
			terms('consent', 'Моя приписка', 'issue'),
			terms('body', issue, 'issue'),
			{
				copies: 'both',
				body: { type: 'columns', gap_mm: 3, columns: [[terms('body', issue, 'issue')], []] }
			},
			terms('heading', 'Мой заголовок', 'issue'),
			text(intake)
		)
	);
	expect(
		replaceText(template, resolveText(template, region([4]), fields)!, issue).blocks[4]
	).toEqual(text(issue));
	for (const i of [0, 3]) {
		const edited = replaceText(
			template,
			resolveText(template, region([i]), fields)!,
			'Новая строка'
		);
		expect(edited.blocks[i]!.print).toEqual(template.blocks[i]!.print);
		expect(edited.blocks[2]).toEqual(template.blocks[2]);
	}
});

it('не угадывает связи при дублировании тела или заголовка', () => {
	const template = model(
		terms('heading', '1'),
		terms('body', intake),
		terms('heading', '2'),
		terms('consent', '3')
	);
	const other = model(...template.blocks, terms('body', intake));
	for (const m of [template, other]) {
		const next = replaceText(m, resolveText(m, region([1]), fields)!, issue);
		expect(next.blocks[1]).toEqual(terms('body', issue, 'issue'));
		expect(next.blocks[0]).toEqual(m.blocks[0]);
		expect(next.blocks[2]).toEqual(m.blocks[2]);
		expect(next.blocks[3]!.print?.terms?.group).toBe(m === template ? 'issue' : 'intake');
		expect(next.blocks[4]).toEqual(m.blocks[4]);
	}
});

it('для копирования берёт только исходник текущего блока даже после ввода в другом поле свойств', () => {
	const value = 'Кому\r\n{клиент.фио}';
	const template = model(
		text('Акт № {заказ.номер}'),
		{ copies: 'both', body: { type: 'signatures', left: 'Левая', right: 'Правая' } },
		{
			copies: 'both',
			body: {
				type: 'fields',
				grid: true,
				rows: [{ label: 'Клиент', value, hide_if_empty: false, bold: true }]
			}
		},
		{ copies: 'both', body: { type: 'typst_code', code: '#text[Код]' } }
	);
	expect(recoverText(template, [0], null, '10')).toBe('Акт № {заказ.номер}');
	const right = { part: 'signature_right', row: null } as const;
	expect(recoverText(template, [1], right, 'Левая')).toBe('Левая');
	expect(recoverText(template, [1], right, 'Из другого документа')).toBe('Правая');
	const label = { part: 'label', row: 0 } as const;
	expect(recoverText(template, [2], label, value.replaceAll('\r', ''))).toBe(value);
	expect(recoverText(template, [2], label, 'Пример заказа')).toBe('Клиент');
	expect(recoverText(template, [3], null, '10')).toBe('#text[Код]');
	expect(recoverText(template, [4], null, 'Левая')).toBeNull();
});
