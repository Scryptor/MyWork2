import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import type { Template } from '$api/Template';
import { editorOf, templateOf } from './editor-fixtures.test-helper.js';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import TemplateFileMenu from './TemplateFileMenu.svelte';
import { createTemplateEditor, type TemplateEditorOptions } from './editor.svelte.js';
import { newBlock } from './defaults.js';
import { ApiError } from '#lib/api/client.js';

const download = vi.hoisted(() => vi.fn());
vi.mock('#lib/platform/download.js', () => ({ downloadBlob: download }));
const exportFile = vi.hoisted(() => vi.fn());
const importFile = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/document-templates.js', async (original) => ({
	...(await original<typeof import('#lib/api/document-templates.js')>()),
	exportTemplateFile: exportFile,
	importTemplateFile: importFile,
	legacyTemplate: async () => null
}));

const editors: ReturnType<typeof createTemplateEditor>[] = [];
function openAct(options: TemplateEditorOptions = {}) {
	const template = templateOf('intake_act', [newBlock('text')]);
	const initial = {
		id: 1,
		kind: template.kind,
		template,
		standard: template,
		version: 2,
		print_warning: null,
		updated_at: null,
		custom: false,
		presets: []
	};
	const writes: Template[] = [];
	const editor = createTemplateEditor(initial, {
		termsInfo: {
			file_version: 7,
			intake_kinds: ['intake_act'],
			issue_kinds: [],
			standard: { text: 'Общие условия', formatted: true },
			has_custom_code: false
		},
		api: {
			getTemplate: async () => initial,
			saveTemplate: async (_kind, t, version) => {
				writes.push(t);
				return { ...initial, template: t, version: version + 1 };
			}
		},
		...options
	});
	editors.push(editor);
	const onmisfit = vi.fn();
	const view = render(TemplateFileMenu, { editor, onmisfit });
	const input = view.container.querySelector<HTMLInputElement>('input[type=file]')!;
	const load = (text = async () => '{}', size = 2) =>
		fireEvent.change(input, { target: { files: [{ text, size }] } });
	const draft = editor.sheet!;
	async function move() {
		expect(await draft.begin([0])).toBe(true);
		draft.stage({
			...template,
			blocks: [{ ...template.blocks[0]!, print: { left_mm: 2, band: false, keep_next: false } }]
		});
		draft.validate(draft.revision, true);
	}
	return { editor, draft, template, writes, load, onmisfit, input, move, view };
}
async function menu(file: 'Сохранить в файл…' | 'Загрузить из файла…') {
	await userEvent.click(screen.getByRole('button', { name: 'Файл' }));
	await userEvent.click(await screen.findByText(file));
}

afterEach(() => {
	for (const editor of editors.splice(0)) editor.dispose();
	toast.clear();
	download.mockReset();
	exportFile.mockReset();
	importFile.mockReset();
});

it.each([
	{ success: true, close: false },
	{ success: false, close: false },
	{ success: true, close: true }
])('поздний ответ загрузки файла не меняет другой редактор — %j', async ({ success, close }) => {
	const first = editorOf(templateOf('intake_act', []));
	const next = editorOf(templateOf('sticker', []));
	const onmisfit = vi.fn();
	const pending = Promise.withResolvers<Template>();
	importFile.mockReturnValue(pending.promise);
	const view = render(TemplateFileMenu, { editor: first, onmisfit });
	const input = view.container.querySelector('input[type="file"]')!;
	await fireEvent.change(input, { target: { files: [{ text: async () => '{}' }] } });
	await waitFor(() => expect(importFile).toHaveBeenCalledOnce());
	if (close) view.unmount();
	else await view.rerender({ editor: next });
	if (success) pending.resolve({ ...first.template, font_size_pt: 16 });
	else pending.reject(new Error('offline'));
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(first.canUndo).toBe(false);
	expect(next.canUndo).toBe(false);
	expect(onmisfit).not.toHaveBeenCalled();
	expect(toast.items).toHaveLength(0);
	first.dispose();
	next.dispose();
});

describe('TemplateFileMenu: «Сохранить в файл»', () => {
	it('when the edits cannot be saved first it says «Не сохранено» and offers to try again', async () => {
		const flush = vi.fn<() => Promise<boolean>>().mockResolvedValue(false);
		const { editor } = openAct();
		editor.flush = flush;
		await userEvent.click(screen.getByRole('button', { name: 'Файл' }));
		await userEvent.click(await screen.findByText('Сохранить в файл…'));
		const notice = toast.items.find((t) => t.message === 'Не сохранено');
		expect(notice).toBeDefined();
		expect(notice!.action?.label).toBe('Повторить');
		expect(exportFile).not.toHaveBeenCalled();
		// «Повторить» saves the edits again and goes on with the file.
		flush.mockResolvedValue(true);
		const blob = new Blob(['{}']);
		exportFile.mockResolvedValue({ blob, filename: 'x.json' });
		await notice!.action!.run();
		expect(flush).toHaveBeenCalledTimes(2);
		await waitFor(() => expect(download).toHaveBeenCalledWith('x.json', blob));
		expect(exportFile).toHaveBeenCalledOnce();
	});
});

it('при смене сеанса до окончания сохранения не начинает экспорт из другой базы', async () => {
	const waiting = Promise.withResolvers<boolean>();
	const editor = editorOf(templateOf('intake_act', []));
	editor.flush = () => waiting.promise;
	render(TemplateFileMenu, { editor, onmisfit: () => {} });
	await userEvent.click(screen.getByRole('button', { name: 'Файл' }));
	await userEvent.click(await screen.findByText('Сохранить в файл…'));
	editor.dispose();
	waiting.resolve(true);
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(exportFile).not.toHaveBeenCalled();
});

it('при смене сеанса во время экспорта не предлагает файл из другой базы', async () => {
	const waiting = Promise.withResolvers<{ blob: Blob; filename: string }>();
	const editor = editorOf(templateOf('intake_act', []));
	exportFile.mockReturnValue(waiting.promise);
	render(TemplateFileMenu, { editor, onmisfit: () => {} });
	await userEvent.click(screen.getByRole('button', { name: 'Файл' }));
	await userEvent.click(await screen.findByText('Сохранить в файл…'));
	await waitFor(() => expect(exportFile).toHaveBeenCalledOnce());
	editor.dispose();
	waiting.resolve({ blob: new Blob(['{}']), filename: 'old.json' });
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(download).not.toHaveBeenCalled();
	expect(toast.items).toHaveLength(0);
});

it.each(['stay', 'discard', 'save'] as const)(
	'незавершённое перемещение перед экспортом — %s',
	async (decision) => {
		const { editor, draft, template, writes, move } = openAct();
		await move();
		const moved = draft.template;
		exportFile.mockResolvedValue({ blob: new Blob(['{}']), filename: 'акт.mwtemplate' });
		await menu('Сохранить в файл…');
		expect(draft.asking).toBe(true);
		expect(exportFile).not.toHaveBeenCalled();
		expect(writes).toEqual([]);
		draft.decide(decision);
		if (decision === 'stay') {
			await new Promise((resolve) => setTimeout(resolve, 0));
			expect(draft.template).toEqual(moved);
			expect(draft.active).toBe(true);
			expect(download).not.toHaveBeenCalled();
		} else {
			await waitFor(() => expect(download).toHaveBeenCalledOnce());
			expect(draft.active).toBe(false);
		}
		expect(writes).toEqual(decision === 'save' ? [moved] : []);
		expect(editor.template).toEqual(decision === 'save' ? moved : template);
	}
);

it('«Повторить» после неудачного экспорта тоже предлагает завершить начатую позже правку', async () => {
	const { editor, draft, writes, move } = openAct();
	vi.spyOn(editor, 'flush').mockResolvedValueOnce(false);
	await menu('Сохранить в файл…');
	const retry = toast.items.find(({ action }) => action?.label === 'Повторить')!.action!;
	await move();
	await retry.run();
	expect(draft.asking).toBe(true);
	expect(exportFile).not.toHaveBeenCalled();
	expect(writes).toEqual([]);
	draft.decide('stay');
});

it('после долгого сохранения можно снова вызвать выбор файла без повторной записи', async () => {
	const { draft, input, writes, move } = openAct();
	await move();
	const picker = vi.spyOn(input, 'click');
	const activation = { isActive: false };
	Object.defineProperty(navigator, 'userActivation', { configurable: true, value: activation });
	try {
		await menu('Загрузить из файла…');
		expect(draft.asking).toBe(true);
		draft.decide('save');
		const choose = await screen.findByRole('button', { name: /Выбрать файл/ });
		expect(picker).not.toHaveBeenCalled();
		activation.isActive = true;
		await userEvent.click(choose);
		expect(picker).toHaveBeenCalledOnce();
		expect(writes).toHaveLength(1);
	} finally {
		Reflect.deleteProperty(navigator, 'userActivation');
	}
});

it('загрузка пустого бланка оставляет выбор и историю до подтверждения проверенного листа', async () => {
	const { editor, draft, template, writes, load } = openAct();
	editor.select([0], { part: 'text', row: null });
	const imported = { ...template, blocks: [] };
	importFile.mockResolvedValue(imported);
	await load();
	await waitFor(() => expect(importFile).toHaveBeenCalledOnce());
	expect(writes).toEqual([]);
	expect(draft.active).toBe(true);
	expect(draft.template).toEqual(imported);
	expect(draft.canConfirm).toBe(false);
	expect(editor.template).toEqual(template);
	expect(editor.canUndo).toBe(false);
	draft.cancel();
	expect(editor.selectedPart).toEqual({ part: 'text', row: null });
	expect(editor.canUndo).toBe(false);
	await load();
	await waitFor(() => expect(draft.active).toBe(true));
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(writes).toEqual([imported]);
	expect(editor.selected).toBe('page');
	expect(editor.selectedPart).toBeNull();
	editor.undo();
	await editor.flush();
	expect(editor.template).toEqual(template);
	expect(editor.selectedPart).toEqual({ part: 'text', row: null });
	expect(editor.canUndo).toBe(false);
});

it('старый редактор принимает проверенную старым сервером модель одним шагом с отменой', async () => {
	const { editor, template, writes, load } = openAct({ termsInfo: null });
	const imported = { ...template, font_size_pt: 13 };
	importFile.mockResolvedValue(imported);
	await load();
	await waitFor(() => expect(writes).toEqual([imported]));
	editor.undo();
	await editor.flush();
	expect(writes).toEqual([imported, template]);
});

it('ошибочные файлы не меняют шаблон и историю, после них можно открыть файл ровно 1 МиБ', async () => {
	const { editor, draft, template, load, writes } = openAct();
	for (const [payload, field, code, message] of [
		[{ format: 'x' }, 'format', 'invalid', 'Это не файл шаблона MyWork'],
		[
			{ format: 'mwtemplate', format_version: 10, template },
			'format_version',
			'unsupported',
			'Файл сделан в более новой версии программы'
		]
	] as const) {
		importFile.mockRejectedValueOnce(
			new ApiError(422, 'validation', 'Проверьте файл', {
				code: 'validation',
				message: 'Проверьте файл',
				fields: [{ field, code, message: 'Ошибка формата' }],
				current_version: null,
				permission: null,
				retry_after_secs: null,
				diagnostics: []
			})
		);
		await load(async () => JSON.stringify(payload));
		await waitFor(() => expect(toast.items.at(-1)?.message).toBe(message));
		expect(importFile.mock.lastCall?.[1]).toEqual(payload);
		expect(draft.active).toBe(false);
		expect(editor.template).toEqual(template);
	}
	expect(importFile).toHaveBeenCalledTimes(2);
	const read = vi.fn(async () => '{}');
	await load(read, 1_048_577);
	expect(read).not.toHaveBeenCalled();
	expect(importFile).toHaveBeenCalledTimes(2);
	expect(toast.items.at(-1)?.message).toContain('1 МиБ');
	expect(draft.active).toBe(false);
	const allowed = { ...template, font_size_pt: 13 };
	importFile.mockResolvedValueOnce(allowed);
	await load(async () => '{}'.padEnd(1_048_576), 1_048_576);
	await waitFor(() => expect(draft.active).toBe(true));
	expect(importFile).toHaveBeenCalledTimes(3);
	expect(draft.template).toEqual(allowed);
	draft.cancel();
	expect(editor.template).toEqual(template);
	expect(editor.canUndo).toBe(false);
	expect(writes).toEqual([]);
});

it.each(['файл', 'неверный файл', 'подтверждение', 'отмена', 'свойства', 'отзыв права'] as const)(
	'старое подтверждение разбора игнорируется после нового действия — %s',
	async (action) => {
		let allowed = true;
		const { editor, draft, template, writes, load, move } = openAct({ can: () => allowed });
		const old = Promise.withResolvers<Template>();
		importFile.mockReturnValueOnce(old.promise);
		await load();
		await waitFor(() => expect(importFile).toHaveBeenCalledOnce());
		const other = { ...template, font_size_pt: 11 };
		switch (action) {
			case 'файл':
				importFile.mockResolvedValueOnce(other);
				await load();
				await waitFor(() => expect(importFile).toHaveBeenCalledTimes(2));
				break;
			case 'неверный файл':
				await load(async () => '{');
				break;
			case 'подтверждение':
				await move();
				expect(await draft.confirm()).toBe(true);
				break;
			case 'отмена':
				await move();
				draft.cancel();
				break;
			case 'свойства':
				editor.edit(other);
				await editor.flush();
				break;
			case 'отзыв права':
				allowed = false;
				break;
		}
		const expected = editor.template;
		const notices = toast.items.slice();
		const count = writes.length;
		old.resolve({ ...template, font_size_pt: 18 });
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(editor.template).toEqual(expected);
		expect(writes).toHaveLength(count);
		expect(draft.active).toBe(action === 'файл');
		expect(draft.template).toEqual(action === 'файл' ? other : expected);
		expect(toast.items).toEqual(notices);
	}
);

it('поздняя ошибка чтения не заменяет сообщение о новом файле', async () => {
	const { load, onmisfit } = openAct();
	const text = Promise.withResolvers<string>();
	await load(() => text.promise);
	await load(async () => '{');
	text.reject(new Error('Ошибка чтения'));
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(onmisfit).toHaveBeenCalledOnce();
	expect(toast.items.map((t) => t.message)).toEqual(['Это не файл шаблона MyWork']);
});

it('отказ в доступе при разборе файла обновляет права редактора и не меняет шаблон', async () => {
	const { editor, draft, load, writes } = openAct();
	importFile.mockRejectedValue(new ApiError(403, 'forbidden', 'Нет доступа', null));
	await load();
	await waitFor(() => expect(toast.items).toHaveLength(1));
	expect(editor.canEdit).toBe(false);
	expect(editor.canUndo).toBe(false);
	expect(draft.active).toBe(false);
	expect(writes).toEqual([]);
});

it('смена документа во время вопроса не открывает диалог выбора в новом редакторе', async () => {
	const { draft, input, view, move } = openAct();
	await move();
	const click = vi.spyOn(input, 'click');
	await menu('Загрузить из файла…');
	expect(draft.asking).toBe(true);
	const next = editorOf(templateOf('sticker', []));
	editors.push(next);
	await view.rerender({ editor: next });
	draft.decide('discard');
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(click).not.toHaveBeenCalled();
});

it.each(['заказ', 'блок'] as const)('смена цели прерывает запрос файла — %s', async (target) => {
	const { editor, draft, load, view, onmisfit } = openAct();
	const pending = Promise.withResolvers<Template>();
	importFile.mockReturnValue(pending.promise);
	await load();
	await waitFor(() => expect(importFile).toHaveBeenCalledOnce());
	const signal = importFile.mock.calls[0]![2] as AbortSignal;
	if (target === 'заказ') await view.rerender({ orderId: 2 });
	else editor.select([0]);
	pending.reject(new Error('Ошибка после перехода'));
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(signal.aborted).toBe(true);
	expect(draft.active).toBe(false);
	expect(onmisfit).not.toHaveBeenCalled();
	expect(toast.items).toHaveLength(0);
});

it.each(['сохранение', 'скачивание', 'повтор'] as const)(
	'выбор на том же листе не отменяет экспорт — %s',
	async (stage) => {
		const { editor } = openAct();
		const saved = Promise.withResolvers<boolean>();
		const downloaded = Promise.withResolvers<{ blob: Blob; filename: string }>();
		const blob = new Blob(['{}']);
		const flush = vi.spyOn(editor, 'flush');
		if (stage === 'сохранение') flush.mockReturnValueOnce(saved.promise);
		if (stage === 'повтор') flush.mockResolvedValueOnce(false);
		exportFile.mockReturnValueOnce(downloaded.promise);
		await menu('Сохранить в файл…');
		if (stage === 'повтор') {
			const retry = toast.items.find(({ action }) => action?.label === 'Повторить')!.action!;
			await retry.run();
		}
		if (stage !== 'сохранение') await waitFor(() => expect(exportFile).toHaveBeenCalledOnce());
		editor.select([0], { part: 'text', row: null });
		saved.resolve(true);
		downloaded.resolve({ blob, filename: 'акт.mwtemplate' });
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(download).toHaveBeenCalledExactlyOnceWith('акт.mwtemplate', blob);
	}
);

it.each(['заказ', 'новая правка', 'другая версия', 'нет прав'] as const)(
	'запоздавший файл не предлагается после смены контекста — %s',
	async (target) => {
		let allowed = true;
		const { editor, view, move, template } = openAct({ can: () => allowed });
		const pending = Promise.withResolvers<{ blob: Blob; filename: string }>();
		exportFile.mockReturnValueOnce(pending.promise);
		await menu('Сохранить в файл…');
		await waitFor(() => expect(exportFile).toHaveBeenCalledOnce());
		if (target === 'заказ') await view.rerender({ orderId: 7 });
		else if (target === 'новая правка') await move();
		else if (target === 'другая версия') editor.edit({ ...template, font_size_pt: 13 });
		else allowed = false;
		pending.resolve({ blob: new Blob(['{}']), filename: 'старый.mwtemplate' });
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(download).not.toHaveBeenCalled();
		expect(toast.items).toHaveLength(0);
	}
);

it('повтор экспорта из уведомления после смены заказа не скачивает другой документ', async () => {
	const { editor, view } = openAct();
	vi.spyOn(editor, 'flush').mockResolvedValueOnce(false);
	exportFile.mockResolvedValue({ blob: new Blob(['{}']), filename: 'новый.mwtemplate' });
	await menu('Сохранить в файл…');
	const retry = toast.items.find(({ action }) => action?.label === 'Повторить')!.action!;
	await view.rerender({ orderId: 8 });
	await retry.run();
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(exportFile).not.toHaveBeenCalled();
	expect(download).not.toHaveBeenCalled();
});

it.each(['чтение', 'сбой чтения', 'разбор', 'сохранение'] as const)(
	'кнопка отменяет открытие файла до появления черновика — %s',
	async (stage) => {
		const { editor, load, draft, template, writes } = openAct();
		const text = Promise.withResolvers<string>();
		const parsed = Promise.withResolvers<Template>();
		const saved = Promise.withResolvers<boolean>();
		const flush = vi.spyOn(editor, 'flush').mockReturnValueOnce(saved.promise);
		importFile.mockReturnValueOnce(parsed.promise);
		const local = stage === 'чтение' || stage === 'сбой чтения';
		if (!local) text.resolve('{}');
		if (stage === 'сохранение') parsed.resolve({ ...template, font_size_pt: 15 });
		await load(() => text.promise);
		if (!local) await waitFor(() => expect(importFile).toHaveBeenCalledOnce());
		if (stage === 'сохранение') await waitFor(() => expect(flush).toHaveBeenCalledOnce());
		const cancel = screen.getByRole('button', { name: /Отменить открытие/ });
		await userEvent.click(cancel);
		if (!local) expect((importFile.mock.calls[0]![2] as AbortSignal).aborted).toBe(true);
		if (stage === 'сбой чтения') text.reject(new Error('Ошибка после отмены'));
		else text.resolve('{}');
		parsed.resolve({ ...template, font_size_pt: 15 });
		saved.resolve(true);
		await new Promise((resolve) => setTimeout(resolve, 0));
		if (local) expect(importFile).not.toHaveBeenCalled();
		expect(cancel).not.toBeInTheDocument();
		expect(draft.active).toBe(false);
		expect(editor.template).toEqual(template);
		expect(writes).toEqual([]);
		expect(toast.items).toHaveLength(0);
	}
);

it.each(['save', 'discard'] as const)(
	'повтор экспорта после сохранения в свойствах учитывает новый черновик — %s',
	async (decision) => {
		const { editor, draft, template, writes } = openAct();
		vi.spyOn(editor, 'flush').mockResolvedValueOnce(false);
		await menu('Сохранить в файл…');
		const retry = toast.items.find(({ action }) => action?.label === 'Повторить')!.action!;
		const fromProperties = { ...template, font_size_pt: 11 };
		editor.edit(fromProperties);
		expect(await editor.flush()).toBe(true);
		expect(writes).toEqual([fromProperties]);
		expect(await draft.begin([0])).toBe(true);
		const fromSheet = { ...template, font_size_pt: 12 };
		draft.stage(fromSheet);
		draft.validate(draft.revision, true);
		exportFile.mockResolvedValueOnce({ blob: new Blob(['{}']), filename: 'акт.mwtemplate' });
		await retry.run();
		expect(draft.asking).toBe(true);
		expect(exportFile).not.toHaveBeenCalled();
		draft.decide(decision);
		await waitFor(() => expect(download).toHaveBeenCalledOnce());
		expect(editor.template).toEqual(decision === 'save' ? fromSheet : fromProperties);
		expect(writes).toEqual(decision === 'save' ? [fromProperties, fromSheet] : [fromProperties]);
	}
);
