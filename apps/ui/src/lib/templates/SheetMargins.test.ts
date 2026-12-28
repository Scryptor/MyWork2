import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { expect, it, vi } from 'vitest';
import type { Block } from '$api/Block';
import type { EditorRegion } from '$api/EditorRegion';
import { createSheetMotion } from './sheet-motion.svelte.js';
import type { Template } from '$api/Template';
import { editorOf, templateOf } from './editor-fixtures.test-helper.js';
import { blockAt, type BlockPath } from './ops.js';
import { createSheetDraft, SHEET_CONTEXT } from './sheet-draft.svelte.js';
import SheetMargins from './SheetMargins.svelte';

const barcode: Block = {
	copies: 'both',
	body: {
		type: 'barcode',
		height_mm: 12,
		align: 'right',
		digits: true,
		fill: false,
		stretch: false
	}
};
function header(free: boolean) {
	const position = {
		...barcode,
		print: { band: false, keep_next: false, picture: { x_mm: 78.5, y_mm: 0, width_mm: 40 } }
	};
	return templateOf('intake_act', [
		{
			copies: 'both',
			print: { band: free, keep_next: true },
			body: { type: 'columns', gap_mm: 6, columns: [[], [free ? position : barcode]] }
		}
	]);
}
function show(model: Template, path: BlockPath | 'page' = 'page', row = false) {
	const editor = editorOf(model);
	const write = vi.spyOn(editor, 'saveDraft');
	const draft = createSheetDraft(editor);
	editor.select(path, row ? { part: 'label', row: 0 } : null);
	const view = render(SheetMargins, {
		props: { editor, draft },
		context: new Map([[SHEET_CONTEXT, () => draft]])
	});
	return {
		editor,
		draft,
		write,
		close() {
			view.unmount();
			draft.dispose();
			editor.dispose();
		}
	};
}
function field(name: string, group: RegExp = /Поля листа/) {
	return within(screen.getByRole('group', { name: group })).getByRole('textbox', { name });
}
const input = (node: HTMLElement, value: string) => fireEvent.input(node, { target: { value } });

it('показывает четыре поля без выделения и открывает правку только при вводе', async () => {
	const model = templateOf('intake_act', []);
	const panel = show(model);
	try {
		expect(screen.getAllByRole('textbox')).toHaveLength(4);
		expect(panel.draft.active).toBe(false);
		const top = field('Сверху');
		top.focus();
		await input(top, '6,5');
		await tick();
		expect(top).toHaveFocus();
		expect(panel.draft.path).toBeNull();
		expect(panel.draft.template.page.margins_mm.top).toBe(6.5);
		expect(panel.editor.template).toEqual(model);
		panel.draft.validate(panel.draft.revision, true);
		expect(panel.draft.canConfirm).toBe(true);
		await input(top, '51');
		expect(panel.draft.canConfirm).toBe(false);
		expect(panel.draft.template.page.margins_mm.top).toBe(6.5);
		panel.draft.cancel();
		await tick();
		expect(field('Сверху')).toHaveValue('3');
		expect(panel.write).not.toHaveBeenCalled();
	} finally {
		panel.close();
	}
});

it('ошибка в первом поле не пропадает при открытии и сбрасывается по отмене', async () => {
	const panel = show(header(true), [0, 1, 0]);
	try {
		await input(field('Слева'), '-1');
		expect(panel.draft.active).toBe(true);
		panel.draft.validate(panel.draft.revision, true);
		expect(panel.draft.canConfirm).toBe(false);
		panel.draft.cancel();
		await tick();
		expect(field('Слева')).toHaveValue('3');
		expect(panel.draft.invalid).toBe(false);
	} finally {
		panel.close();
	}
});

it('у свободного кода только X и Y, быстрые изменения страницы и рисунка образуют один черновик', async () => {
	const panel = show(header(true), [0, 1, 0]);
	try {
		const ready = Promise.withResolvers<boolean>();
		vi.spyOn(panel.editor, 'flush').mockImplementationOnce(() => ready.promise);
		expect(screen.getAllByRole('textbox')).toHaveLength(6);
		const x = field('От левого края экземпляра', /Штрихкод/);
		const y = field('От верха участка', /Штрихкод/);
		expect(x).toHaveValue('78,5');
		await input(x, '60');
		await input(x, '60,5');
		await input(y, '2');
		await input(field('Снизу'), '4');
		expect(panel.draft.starting).toBe(true);
		ready.resolve(true);
		await vi.waitFor(() => expect(panel.draft.active).toBe(true));
		expect(panel.draft.template.page.margins_mm.bottom).toBe(4);
		expect(blockAt(panel.draft.template, [0, 1, 0])?.print).toEqual({
			band: false,
			keep_next: false,
			picture: { x_mm: 60.5, y_mm: 2, width_mm: 40 }
		});
		expect(panel.write).not.toHaveBeenCalled();
	} finally {
		panel.close();
	}
});

it('старая шапка остаётся в колонках, исходный блок без print восстанавливается после обнуления', async () => {
	const model = header(false);
	const panel = show(model, [0, 1, 0]);
	try {
		const group = /Штрихкод.*колонка 2/;
		expect(screen.getAllByRole('textbox')).toHaveLength(7);
		await input(field('Слева', group), '2,5');
		await input(field('Справа', group), '3');
		await input(field('Перед блоком', group), '1');
		const changed = panel.draft.template;
		expect(blockAt(changed, [0, 1, 0])?.print).toEqual({
			band: false,
			keep_next: false,
			left_mm: 2.5,
			right_mm: 3,
			before_mm: 1
		});
		expect(changed.blocks[0]!.print).toEqual(model.blocks[0]!.print);
		for (const label of ['Слева', 'Справа', 'Перед блоком']) await input(field(label, group), '0');
		expect(panel.draft.template).toEqual(model);
	} finally {
		panel.close();
	}
});

it('стрелки считают сдвиг от введённых отступов, а Esc возвращает исходную шапку', async () => {
	const model = header(false);
	const path = [0, 1, 0];
	const panel = show(model, path);
	const { draft } = panel;
	try {
		const selected: EditorRegion = {
			path,
			part: 'graphic',
			role: 'service',
			row: null,
			rect_mm: { x: 166, y: 3, width: 38, height: 16 }
		};
		panel.editor.select(path, { part: 'graphic', row: null });
		const pages = [{ width_mm: 210, height_mm: 297, regions: [selected], issues: [] }];
		const motion = createSheetMotion(
			() => ({
				draft,
				template: draft.template,
				pages,
				selected,
				fresh: true,
				enabled: true,
				failed: false
			}),
			vi.fn(),
			vi.fn(),
			vi.fn()
		);
		const group = /Штрихкод.*колонка 2/;
		await input(field('Слева', group), '2');
		await input(field('Справа', group), '3');
		await vi.waitFor(() => expect(draft.starting).toBe(false));
		const offsets = () => blockAt(draft.template, path)?.print;
		expect(offsets()).toMatchObject({ left_mm: 2, right_mm: 3 });
		expect(motion.step('ArrowRight', true)).toBe(true);
		expect(offsets()).toMatchObject({ left_mm: 2, right_mm: 2 });
		motion.received(draft.revision);
		motion.step('ArrowLeft', true);
		expect(offsets()).toMatchObject({ left_mm: 2, right_mm: 3 });
		expect(draft.originBlock).toEqual(barcode);
		draft.cancel();
		await tick();
		expect(draft.template).toEqual(model);
		expect(panel.write).not.toHaveBeenCalled();
	} finally {
		panel.close();
	}
});

it('для строки таблицы отступ меняет всю таблицу, сохраняя строки и выбор', async () => {
	const block: Block = {
		copies: 'both',
		body: {
			type: 'fields',
			grid: false,
			rows: [{ label: 'Клиент', value: 'Пример', bold: false, hide_if_empty: false }]
		}
	};
	const panel = show(templateOf('intake_act', [block]), [0], true);
	try {
		await input(field('Слева', /Вся таблица/), '2');
		await tick();
		expect(panel.draft.template.blocks[0]?.body).toEqual(block.body);
		expect(panel.draft.template.blocks[0]?.print?.left_mm).toBe(2);
		expect(panel.draft.selectedPart).toEqual({ part: 'label', row: 0 });
	} finally {
		panel.close();
	}
});

it('во время подготовки другой правки число нельзя ввести в неподключённую панель', async () => {
	const panel = show(header(true), [0, 1, 0]);
	const ready = Promise.withResolvers<boolean>();
	try {
		vi.spyOn(panel.editor, 'flush').mockImplementationOnce(() => ready.promise);
		const external = panel.draft.begin([0, 1, 0]);
		await tick();
		expect(field('Сверху')).toBeDisabled();
		ready.resolve(true);
		expect(await external).toBe(true);
		await tick();
		expect(field('Сверху')).toBeEnabled();
		await input(field('Сверху'), '8,5');
		expect(panel.draft.template.page.margins_mm.top).toBe(8.5);
	} finally {
		ready.resolve(false);
		panel.close();
	}
});

it('при переходе до завершения другой записи редактор спрашивает про введённые поля', async () => {
	const panel = show(header(true));
	const ready = Promise.withResolvers<boolean>();
	try {
		vi.spyOn(panel.editor, 'flush').mockImplementationOnce(() => ready.promise);
		await input(field('Сверху'), '8,5');
		const leave = panel.draft.leave();
		expect(panel.draft.asking).toBe(true);
		panel.draft.validate(panel.draft.revision, true);
		expect(panel.draft.canConfirm).toBe(false);
		ready.resolve(true);
		await tick();
		panel.draft.decide('stay');
		expect(await leave).toBe(false);
		expect(panel.draft.template.page.margins_mm.top).toBe(8.5);
		expect(panel.draft.canConfirm).toBe(true);
	} finally {
		ready.resolve(false);
		panel.close();
	}
});

it('после неудачной подготовки повтор сохраняет набранное число в черновике', async () => {
	const panel = show(header(true), [0, 1, 0]);
	try {
		vi.spyOn(panel.editor, 'flush').mockResolvedValueOnce(false);
		await input(field('Сверху'), '8,5');
		await tick();
		expect(panel.draft.active).toBe(true);
		expect(panel.draft.template.page.margins_mm.top).toBe(8.5);
		panel.draft.validate(panel.draft.revision, true);
		expect(panel.draft.canConfirm).toBe(false);
		expect(panel.draft.awaitingSave).toBe(true);
		expect(await panel.draft.retrySave()).toBe(true);
		expect(panel.draft.template.page.margins_mm.top).toBe(8.5);
		expect(panel.draft.canConfirm).toBe(true);
		expect(panel.write).not.toHaveBeenCalled();
	} finally {
		panel.close();
	}
});

it('когда поля страницы освобождают место, ошибка исчезает и допустимый отступ попадает в черновик', async () => {
	const model = header(false);
	model.page.landscape = true;
	model.layout = 'two_across';
	const panel = show(model, [0, 1, 0]);
	try {
		await input(field('Сверху'), '50');
		const before = field('Перед блоком', /Штрихкод/);
		await input(before, '170');
		await fireEvent.blur(before);
		expect(panel.draft.invalid).toBe(true);
		await input(field('Сверху'), '6');
		await tick();
		expect(panel.draft.invalid).toBe(false);
		await fireEvent.blur(before);
		expect(before).toHaveValue('170');
		expect(blockAt(panel.draft.template, [0, 1, 0])?.print?.before_mm).toBe(170);
	} finally {
		panel.close();
	}
});
