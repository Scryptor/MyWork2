// @vitest-environment node
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { DocumentKind } from '$api/DocumentKind';
import type { DocumentTemplate } from '$api/DocumentTemplate';
import type { Template } from '$api/Template';
import { ApiError } from '#lib/api/client.js';
import {
	confirmSessionEnd,
	discardQueues,
	hasUnsaved,
	resetSession,
	settleQueues
} from '#lib/app/session-reset.js';
import { closeTemplateEditor, createTemplateEditor, type TemplateEditor } from './editor.svelte.js';

const updateSettings = vi.hoisted(() => vi.fn());
const getSettings = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/catalogs.js', () => ({ updateSettings, getSettings }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can: () => true,
		settings: { issue_terms: 'Позднее обновление', issue_terms_formatted: true },
		refreshCatalogs: async () => {}
	}
}));

const kind = 'intake_act';
const original: Template = {
	kind,
	page: { size: 'a4', landscape: true, margins_mm: { left: 6, right: 6, bottom: 0, top: 6 } },
	layout: 'two_across',
	font_size_pt: 9,
	blocks: [
		{
			copies: 'both',
			body: {
				type: 'text',
				text: 'Акт',
				size_pt: null,
				bold: false,
				align: 'left',
				one_line: false,
				frame: false,
				numbered: false
			}
		}
	]
};
const initial: DocumentTemplate = {
	id: 1,
	kind,
	template: original,
	standard: original,
	custom: false,
	presets: [],
	print_warning: null,
	updated_at: null,
	version: 4
};
const info = {
	file_version: 7,
	standard: { text: 'Типовые', formatted: true },
	intake_kinds: [kind] as DocumentKind[],
	issue_kinds: [],
	has_custom_code: false
};
const moved = (left: number): Template => ({
	...original,
	blocks: [{ ...original.blocks[0]!, print: { left_mm: left, band: false, keep_next: false } }]
});
const conflict = new ApiError(409, 'conflict', 'Текст изменён', null);
const offline = new ApiError(0, 'network', 'Нет сети', null);
const denied = new ApiError(403, 'forbidden', 'Нет права', null);
const invalid = new ApiError(422, 'validation', 'Ошибка', null);

let ed: TemplateEditor;
function open(template: Template = original) {
	let current = { ...initial, template };
	const api = {
		getTemplate: vi.fn(async () => current),
		saveTemplate: vi.fn(async (_kind: DocumentKind, template: Template, version: number) => {
			if (JSON.stringify(template) === JSON.stringify(current.template)) return current;
			if (version !== current.version) throw conflict;
			current = {
				...current,
				template: structuredClone(template),
				version: version + 1,
				custom: true
			};
			return current;
		})
	};
	const refreshAccess = vi.fn(async () => {});
	ed = createTemplateEditor(current, { api, termsInfo: info, refreshAccess });
	ed.select(template.blocks.length ? [0] : 'page');
	return {
		api,
		draft: ed.sheet!,
		refreshAccess,
		elsewhere(template: Template) {
			current = { ...current, template, version: current.version + 1 };
		},
		current: () => current
	};
}
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	ed?.dispose();
	vi.resetAllMocks();
	vi.useRealTimers();
});

it('sheet_draft_is_one_write', async () => {
	const { api, draft } = open();
	expect(await draft.begin([0])).toBe(true);
	for (let i = 1; i <= 30; i++) draft.stage(moved(i));
	await vi.advanceTimersByTimeAsync(1500);
	expect(draft.template).toEqual(moved(30));
	expect(ed.template).toEqual(original);
	expect(ed.canUndo).toBe(false);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	draft.validate(draft.revision - 1, true);
	expect(await draft.confirm()).toBe(false);
	draft.validate(draft.revision, false);
	expect(await draft.confirm()).toBe(false);
	draft.validate(draft.revision, true);
	const first = draft.confirm();
	expect(await draft.confirm()).toBe(false);
	expect(await first).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, moved(30), initial.version);
	expect(ed.template).toEqual(moved(30));
	expect(draft.active).toBe(false);
	ed.undo();
	expect(ed.template).toEqual(original);
	expect(ed.canUndo).toBe(false);
	await ed.flush();
	ed.redo();
	await ed.flush();
	expect(ed.template).toEqual(moved(30));
	expect(ed.canRedo).toBe(false);
});

it('sheet_draft_conflict', async () => {
	const { api, draft, elsewhere } = open();
	await draft.begin([0]);
	draft.stage(moved(2));
	draft.validate(draft.revision, true);
	elsewhere(moved(3));
	expect(await draft.confirm()).toBe(false);
	expect(draft.template).toEqual(moved(2));
	expect(ed.template).toEqual(moved(3));
	expect(draft.conflict).toMatchObject({ mode: 'template', version: 5, theirs: moved(3) });
	expect(await draft.confirm()).toBe(false);
	expect(api.saveTemplate).toHaveBeenCalledTimes(1);
	expect(ed.canUndo).toBe(false);
	draft.keepMine();
	expect(await draft.confirm()).toBe(false);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenLastCalledWith(kind, moved(2), 5);
	ed.undo();
	await ed.flush();
	expect(ed.template).toEqual(moved(3));
	expect(ed.canUndo).toBe(false);
});

it('повтор после потери ответа использует исходную версию, не делает вторую запись и шаг', async () => {
	const { api, draft, current } = open();
	const save = api.saveTemplate.getMockImplementation()!;
	api.saveTemplate.mockImplementationOnce(async (...args) => {
		await save(...args);
		throw offline;
	});
	await draft.begin([0]);
	draft.stage(moved(3));
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(false);
	expect(draft.template).toEqual(moved(3));
	expect(ed.canUndo).toBe(false);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenLastCalledWith(kind, moved(3), 4);
	expect(current().version).toBe(5);
	expect(ed.version).toBe(5);
	ed.undo();
	expect(ed.canUndo).toBe(false);
	await ed.flush();
});

it('не отправляет черновик при завершении очередей, отмене, после повторного открытия и при закрытии', async () => {
	const { api, draft } = open();
	await draft.begin([0]);
	draft.stage(moved(3));
	const stale = draft.revision;
	expect(hasUnsaved()).toBe(true);
	expect(await settleQueues()).toBe(false);
	draft.cancel();
	expect(hasUnsaved()).toBe(false);
	await draft.begin([0]);
	draft.stage(moved(1));
	draft.validate(stale, true);
	expect(await draft.confirm()).toBe(false);
	draft.validate(draft.revision, true);
	closeTemplateEditor(ed);
	expect(await draft.confirm()).toBe(false);
	await vi.runAllTimersAsync();
	expect(hasUnsaved()).toBe(false);
	expect(api.saveTemplate).not.toHaveBeenCalled();
});

it('отложенный ввод сохраняется до начала жеста, отказ прерывает начало', async () => {
	const { api, draft } = open();
	ed.edit(moved(2), 'отступ');
	api.saveTemplate.mockRejectedValueOnce(offline);
	expect(await draft.begin([0])).toBe(false);
	expect(draft.active).toBe(false);
	expect(await draft.begin([0])).toBe(true);
	expect(draft.version).toBe(5);
	expect(draft.template).toEqual(moved(2));
	draft.stage(moved(3));
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenLastCalledWith(kind, moved(3), 5);
});

it.each(['cancel', 'leave', 'session', 'close'])(
	'не начинает жест после %s во время flush',
	async (why) => {
		const { api, draft } = open();
		const gate = Promise.withResolvers<DocumentTemplate>();
		api.saveTemplate.mockReturnValueOnce(gate.promise);
		ed.edit(moved(1), 'отступ');
		const start = draft.begin([0]);
		await vi.advanceTimersByTimeAsync(0);
		expect(api.saveTemplate).toHaveBeenCalledTimes(1);
		if (why === 'cancel') draft.cancel();
		if (why === 'session') resetSession();
		if (why === 'close') closeTemplateEditor(ed);
		if (why === 'leave') expect(await draft.leave()).toBe(true);
		gate.resolve({ ...initial, version: 5, template: moved(1) });
		expect(await start).toBe(false);
		expect(draft.active).toBe(false);
		await vi.runAllTimersAsync();
		expect(api.saveTemplate).toHaveBeenCalledTimes(1);
	}
);

it('до ответа не меняет ни отправляемый снимок, ни выбор, ни историю', async () => {
	const { api, draft } = open();
	const gate = Promise.withResolvers<DocumentTemplate>();
	api.saveTemplate.mockReturnValueOnce(gate.promise);
	await draft.begin([0]);
	const next = moved(3);
	draft.stage(next);
	draft.validate(draft.revision, true);
	next.blocks[0]!.print!.left_mm = 99;
	const sent = draft.confirm();
	await vi.advanceTimersByTimeAsync(0);
	draft.cancel();
	draft.stage(moved(4));
	ed.edit(moved(5));
	ed.resetToStandard();
	ed.applyPreset(moved(6));
	ed.select('page');
	ed.undo();
	expect(ed.selected).toEqual([0]);
	expect(draft.template).toEqual(moved(3));
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, moved(3), 4);
	expect(ed.canUndo).toBe(false);
	gate.resolve({ ...initial, version: 5, template: moved(3) });
	expect(await sent).toBe(true);
	expect(ed.template).toEqual(moved(3));
});

it('после выхода запоздалый результат не меняет историю и не открывает старый ввод', async () => {
	const { api, draft } = open();
	const gate = Promise.withResolvers<DocumentTemplate>();
	api.saveTemplate.mockReturnValueOnce(gate.promise);
	await draft.begin([0]);
	draft.stage(moved(1));
	draft.validate(draft.revision, true);
	const sent = draft.confirm();
	await vi.advanceTimersByTimeAsync(0);
	resetSession();
	gate.resolve({ ...initial, version: 5, template: moved(1) });
	expect(await sent).toBe(false);
	expect(ed.template).toEqual(original);
	expect(draft.active).toBe(false);
	expect(await draft.begin([0])).toBe(false);
});

it('во время выбора не открывает второй переход, сохраняет только по явной команде', async () => {
	const { api, draft } = open();
	await draft.begin([0]);
	draft.stage(moved(2));
	const stay = draft.leave();
	expect(draft.asking).toBe(true);
	expect(await draft.leave()).toBe(false);
	draft.decide('stay');
	expect(await stay).toBe(false);
	expect(draft.active).toBe(true);
	const discard = draft.leave();
	draft.decide('discard');
	expect(await discard).toBe(true);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	await draft.begin([0]);
	draft.stage(moved(2));
	draft.validate(draft.revision, true);
	api.saveTemplate.mockRejectedValueOnce(invalid);
	const refused = draft.leave();
	draft.decide('save');
	expect(await refused).toBe(false);
	expect(draft.template).toEqual(moved(2));
	expect(draft.error).toBeTruthy();
	draft.stage(moved(3));
	draft.validate(draft.revision, true);
	const save = draft.leave();
	draft.decide('save');
	expect(await save).toBe(true);
	expect(api.saveTemplate).toHaveBeenLastCalledWith(kind, moved(3), 4);
});

it('не смешивает договор и шаблон, при конфликте сохраняет только выбранную группу относительно показанной версии', async () => {
	const { api, draft } = open();
	const expected = { text: '  <p>Первые</p>\r\n', formatted: false };
	const mine = { text: 'Мои', formatted: true };
	getSettings.mockResolvedValueOnce({ issue_terms: expected.text, issue_terms_formatted: false });
	getSettings.mockResolvedValueOnce({ issue_terms: 'Другие', issue_terms_formatted: true });
	updateSettings
		.mockRejectedValueOnce(conflict)
		.mockResolvedValueOnce({ issue_terms: mine.text, issue_terms_formatted: true });
	expect(await draft.begin([0], 'issue')).toBe(true);
	expect(draft.terms).toEqual({ group: 'issue', value: expected });
	draft.stage(moved(4));
	draft.stageTerms({ group: 'intake', value: mine });
	expect(draft.terms?.value).toEqual(expected);
	draft.stageTerms({ group: 'issue', value: mine });
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(false);
	expect(draft.conflict).toMatchObject({
		mode: 'terms',
		theirs: { text: 'Другие', formatted: true }
	});
	expect(draft.terms?.value).toEqual(mine);
	expect(await draft.confirm()).toBe(false);
	expect(updateSettings).toHaveBeenCalledExactlyOnceWith({
		issue_terms: mine.text,
		issue_terms_guard: { expected, formatted: true }
	});
	draft.keepMine();
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(updateSettings).toHaveBeenLastCalledWith({
		issue_terms: mine.text,
		issue_terms_guard: { expected: { text: 'Другие', formatted: true }, formatted: true }
	});
	expect(api.saveTemplate).not.toHaveBeenCalled();
	expect(ed.canUndo).toBe(false);
});

it('после отказа в доступе не повторяет PATCH при уходе или отмене', async () => {
	const { draft } = open();
	getSettings.mockResolvedValueOnce({ issue_terms: 'Было', issue_terms_formatted: false });
	updateSettings.mockRejectedValueOnce(denied);
	await draft.begin([0], 'issue');
	draft.stageTerms({ group: 'issue', value: { text: 'Мои', formatted: true } });
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(false);
	expect(draft.terms?.value.text).toBe('Мои');
	expect(await settleQueues()).toBe(false);
	discardQueues();
	expect(updateSettings).toHaveBeenCalledTimes(1);
	expect(draft.active).toBe(false);
});

it('после 403 проверяет право, удерживает отказ и ввод до явного повтора', async () => {
	const { api, draft, refreshAccess } = open();
	refreshAccess.mockRejectedValueOnce(offline);
	api.saveTemplate.mockRejectedValueOnce(denied);
	await draft.begin([0]);
	draft.stage(moved(2));
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(false);
	expect(await draft.confirm()).toBe(false);
	expect(refreshAccess).toHaveBeenCalledTimes(1);
	expect(ed.canEdit).toBe(false);
	expect(draft.template).toEqual(moved(2));
	expect(await settleQueues()).toBe(false);
	await ed.checkAccess();
	expect(ed.canEdit).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledTimes(1);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledTimes(2);
});

it('отключает лист у старого сервера и наклеек, для Typst разрешает только правку шаблона', async () => {
	const standalone = createTemplateEditor(initial, { termsInfo: null });
	expect(standalone.sheet).toBeNull();
	standalone.dispose();
	const sticker: Template = { ...original, kind: 'sticker' };
	const label = createTemplateEditor(
		{ ...initial, kind: 'sticker', template: sticker, standard: sticker },
		{ termsInfo: info }
	);
	expect(label.sheet).toBeNull();
	label.dispose();
	const code: Template = {
		...original,
		blocks: [{ copies: 'both', body: { type: 'typst_code', code: '#code' } }]
	};
	ed = createTemplateEditor({ ...initial, template: code }, { termsInfo: info });
	expect(await ed.sheet!.begin([0], 'issue')).toBe(false);
	expect(await ed.sheet!.begin([0])).toBe(true);
});

it('после 403 в старом режиме не отправляет ту же правку при уходе и завершении очередей', async () => {
	const { api, refreshAccess } = open();
	api.saveTemplate.mockRejectedValueOnce(denied);
	ed.edit(moved(2));
	await vi.advanceTimersByTimeAsync(0);
	expect(refreshAccess).toHaveBeenCalledOnce();
	expect(await ed.flush()).toBe(false);
	expect(await settleQueues()).toBe(false);
	expect(api.saveTemplate).toHaveBeenCalledTimes(1);
	expect(ed.unsaved).toBe(true);
	ed.status.autosave.retry();
	await vi.advanceTimersByTimeAsync(0);
	expect(api.saveTemplate).toHaveBeenCalledTimes(2);
	expect(ed.unsaved).toBe(false);
});

it('нельзя сохранить изменение через ссылку на уже проверенную модель без новой проверки', async () => {
	const { draft, api } = open();
	await draft.begin([0]);
	draft.stage(moved(2));
	draft.validate(draft.revision, true);
	Reflect.set(draft.template.blocks[0]!.print!, 'left_mm', 81);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, moved(2), 4);
});

it('не отправляет прежнее число после ввода недопустимого размера', async () => {
	const { draft, api } = open();
	await draft.begin([0]);
	const width = Symbol('ширина');
	const height = Symbol('высота');
	draft.stage(moved(1));
	draft.validate(draft.revision, true);
	draft.invalidField(width, true);
	draft.invalidField(height, true);
	draft.stage(moved(2));
	draft.validate(draft.revision, true);
	draft.invalidField(width, false);
	expect(await draft.confirm()).toBe(false);
	draft.invalidField(height, false);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, moved(2), 4);
});

it('после отмены чтения договора остаётся только новый черновик', async () => {
	const { draft } = open();
	const settings = Promise.withResolvers<object>();
	getSettings.mockReturnValueOnce(settings.promise);
	const previous = draft.begin([0], 'issue');
	await vi.advanceTimersByTimeAsync(0);
	draft.cancel();
	expect(await draft.begin([0])).toBe(true);
	draft.stage(moved(2));
	settings.resolve({ issue_terms: 'Предыдущий', issue_terms_formatted: true });
	expect(await previous).toBe(false);
	expect(draft.template).toEqual(moved(2));
	expect(draft.terms).toBeNull();
});

it('при выходе сохранить можно только проверенный снимок и только после явного решения', async () => {
	const { api, draft } = open();
	await draft.begin([0]);
	draft.stage(moved(2));
	const pending = confirmSessionEnd();
	expect(draft.asking).toBe(true);
	draft.decide('save');
	expect(await pending).toBe(false);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	draft.validate(draft.revision, true);
	const cancel = confirmSessionEnd();
	draft.decide('stay');
	expect(await cancel).toBe(false);
	expect(draft.active).toBe(true);
	const save = confirmSessionEnd();
	draft.decide('save');
	expect(await save).toBe(true);
	expect(await settleQueues()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, moved(2), 4);
});

it('смена сеанса до отправки завершает подтверждение без запроса и шага истории', async () => {
	const { api, draft } = open();
	await draft.begin([0]);
	draft.stage(moved(2));
	draft.validate(draft.revision, true);
	const sent = draft.confirm();
	resetSession();
	await vi.advanceTimersByTimeAsync(0);
	expect(await Promise.race([sent, Promise.resolve('зависло')])).toBe(false);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	expect(ed.canUndo).toBe(false);
});

it('принудительный выход до обновления номера сеанса прерывает ещё не начатый PUT', async () => {
	const { api, draft } = open();
	await draft.begin([0]);
	draft.stage(moved(1));
	draft.validate(draft.revision, true);
	const pending = draft.confirm();
	discardQueues();
	expect(await pending).toBe(false);
	await vi.advanceTimersByTimeAsync(0);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	expect(ed.template).toEqual(initial.template);
});

it('после потери ответа возврат к исходному шаблону требует сверки с сервером', async () => {
	const { api, draft, current } = open();
	const save = api.saveTemplate.getMockImplementation()!;
	api.saveTemplate.mockImplementationOnce(async (...args) => {
		await save(...args);
		throw offline;
	});
	await draft.begin([0]);
	draft.stage(moved(3));
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(false);
	expect(current().template).toEqual(moved(3));
	api.saveTemplate.mockRejectedValueOnce(invalid);
	draft.stage(moved(4));
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(false);
	draft.stage(original);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(false);
	expect(draft.template).toEqual(original);
	expect(draft.conflict).toMatchObject({ mode: 'template', version: 5, theirs: moved(3) });
	expect(current().version).toBe(5);
	expect(ed.canUndo).toBe(false);
	draft.keepMine();
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(current().template).toEqual(original);
	expect(current().version).toBe(6);
	ed.undo();
	expect(ed.template).toEqual(moved(3));
	await ed.flush();
});

it('совпадающий файл сверяется с мастерской без новой версии и шага в истории', async () => {
	const { api, draft } = open();
	expect(draft.previewFile(original)).toBe(true);
	draft.validate(draft.revision, true);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, original, initial.version);
	expect(ed.version).toBe(initial.version);
	expect(ed.canUndo).toBe(false);
	expect(ed.canRedo).toBe(false);
});

it('файл со стандартным бланком заменяет повреждённую запись с тем же видом на экране', async () => {
	const damaged = { ...initial, print_warning: 'Сохранённый шаблон повреждён' };
	const repaired = { ...initial, version: initial.version + 1 };
	const api = {
		getTemplate: async () => repaired,
		saveTemplate: vi.fn(async () => repaired)
	};
	ed = createTemplateEditor(damaged, { api, termsInfo: info });
	expect(ed.canReset).toBe(true);
	const draft = ed.sheet!;
	expect(draft.previewFile(original)).toBe(true);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, original, initial.version);
	expect(ed.version).toBe(repaired.version);
	expect(ed.printWarning).toBeNull();
	expect(ed.canReset).toBe(false);
	expect(ed.canUndo).toBe(false);
});

it('при импорте прежнего файла после чужой правки отмена замены возвращает чужую версию', async () => {
	const { api, draft, elsewhere, current } = open();
	elsewhere(moved(3));
	expect(draft.previewFile(original)).toBe(true);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(false);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, original, initial.version);
	expect(draft.conflict).toMatchObject({ mode: 'template', version: 5, theirs: moved(3) });
	expect(draft.template).toEqual(original);
	expect(ed.canUndo).toBe(false);
	draft.keepMine();
	expect(await draft.confirm()).toBe(false);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(current().template).toEqual(original);
	expect(current().version).toBe(6);
	ed.undo();
	await ed.flush();
	expect(current().template).toEqual(moved(3));
	expect(ed.canUndo).toBe(false);
});

it('при локальном совпадении без обрыва и после 422 лишних запросов нет', async () => {
	const { api, draft } = open();
	await draft.begin([0]);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	await draft.begin([0]);
	draft.stage(moved(2));
	draft.validate(draft.revision, true);
	api.saveTemplate.mockRejectedValueOnce(invalid);
	expect(await draft.confirm()).toBe(false);
	draft.stage(original);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledTimes(1);
	expect(ed.canUndo).toBe(false);
});

it.each(['save', 'discard'] as const)(
	'после перестановки блоков сверяет отложенную команду при %s',
	async (decision) => {
		const { draft, elsewhere, current } = open();
		const shifted: Template = {
			...original,
			blocks: [{ copies: 'both', body: { type: 'separator' } }, ...original.blocks]
		};
		await draft.begin([0]);
		draft.stage(moved(3));
		draft.validate(draft.revision, true);
		elsewhere(shifted);
		expect(await draft.confirm()).toBe(false);
		draft.keepMine();
		draft.validate(draft.revision, true);
		const target = decision === 'save' ? ed.template : draft.template;
		const remove = vi.fn();
		ed.transition(remove, { template: target, path: [0] });
		draft.decide(decision);
		await vi.advanceTimersByTimeAsync(0);
		expect(draft.active).toBe(false);
		expect(current().template).toEqual(decision === 'save' ? moved(3) : shifted);
		expect(remove).not.toHaveBeenCalled();
		if (decision === 'discard') expect(ed.selected).toBe('page');
	}
);

it('после отмены правки неизменная цель остаётся доступной', async () => {
	const { draft } = open();
	const withSecond: Template = {
		...original,
		blocks: [...original.blocks, { copies: 'both', body: { type: 'separator' } }]
	};
	ed.edit(withSecond);
	await draft.begin([0]);
	draft.stage({ ...withSecond, blocks: [moved(3).blocks[0]!, withSecond.blocks[1]!] });
	ed.transition(() => ed.select([1]), { template: draft.template, path: [1] });
	draft.decide('discard');
	await vi.advanceTimersByTimeAsync(0);
	expect(ed.selected).toEqual([1]);
});

it('часть блока хранится в шаге истории, замена модели и явный выбор блока не наследуют её', async () => {
	const { draft } = open();
	const part = { part: 'text' as const, row: null };
	const path = [0];
	ed.select(path, part);
	expect(ed.selectedPart).toEqual(part);
	await draft.begin([...path]);
	draft.stage(moved(3));
	expect(draft.selectedPart).toEqual(part);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(ed.selectedPart).toEqual(part);
	ed.resetToStandard();
	expect(ed.selectedPart).toBeNull();
	ed.undo();
	expect(ed.selectedPart).toEqual(part);
	ed.redo();
	expect(ed.selectedPart).toBeNull();
	ed.undo();
	ed.applyPreset(moved(5));
	expect(ed.selectedPart).toBeNull();
	ed.undo();
	expect(ed.selectedPart).toEqual(part);
	ed.select([0]);
	expect(ed.selectedPart).toBeNull();
	await ed.flush();
});

it('перемещение значения между идентичными строками не пишет модель и не создаёт лишний шаг', async () => {
	const { api } = open();
	const row = { label: 'Клиент', value: 'Пример', bold: false, hide_if_empty: false };
	const template: Template = {
		...original,
		blocks: [{ copies: 'both', body: { type: 'fields', grid: true, rows: [row, { ...row }] } }]
	};
	ed.edit(template);
	await ed.flush();
	api.saveTemplate.mockClear();
	ed.select([0], { part: 'value', row: 0 });
	ed.edit(structuredClone(template), undefined, { part: 'value', row: 1 });
	await ed.flush();
	expect(ed.selectedPart).toEqual({ part: 'value', row: 1 });
	expect(api.saveTemplate).not.toHaveBeenCalled();
	ed.undo();
	expect(ed.template).toEqual(original);
	await ed.flush();
	ed.redo();
	expect(ed.selectedPart).toEqual({ part: 'value', row: 1 });
	await ed.flush();
});

it('после отброшенного шага предыдущую проверенную правку можно подтвердить явно', async () => {
	const { api, draft } = open();
	expect(await draft.begin([0])).toBe(true);
	draft.stage(moved(3));
	draft.validate(draft.revision, true);
	draft.rejectPosition('За краем');
	expect(draft.placementError).toBe('За краем');
	expect(draft.canConfirm).toBe(true);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	expect(draft.template).toEqual(moved(3));
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledTimes(1);
	expect(draft.placementError).toBeNull();
	expect(ed.template).toEqual(moved(3));
});

it('уведомление о возврате не разрешает непроверенный черновик', async () => {
	const { api, draft } = open();
	expect(await draft.begin([0])).toBe(true);
	draft.stage(moved(3));
	draft.rejectPosition('За краем');
	expect(draft.canConfirm).toBe(false);
	expect(await draft.confirm()).toBe(false);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	draft.stage(moved(2));
	expect(draft.placementError).toBeNull();
	draft.rejectPosition('Пересечение');
	draft.cancel();
	expect(draft.placementError).toBeNull();
	expect(ed.template).toBe(original);
});

it('признак временного участка принадлежит одной правке и переживает изменение свойств', async () => {
	const { draft } = open();
	expect(await draft.begin([0])).toBe(true);
	expect(draft.temporaryBand).toBeNull();
	draft.stage(moved(3), [0], null, 0);
	expect(draft.temporaryBand).toBe(0);
	draft.stage(moved(2));
	expect(draft.temporaryBand).toBe(0);
	draft.cancel();
	expect(draft.temporaryBand).toBeNull();
	expect(await draft.begin([0])).toBe(true);
	expect(draft.temporaryBand).toBeNull();
});

it.each(['stay', 'discard', 'cancel', 'session'] as const)(
	'отложенное восстановление не переходит в другую правку при %s',
	async (choice) => {
		const { draft } = open();
		const restore = vi.fn(() => draft.stage(moved(1)));
		await draft.begin([0]);
		draft.stage(moved(2));
		const leaving = draft.leave();
		expect(draft.deferUntilStay(restore)).toBe(true);
		expect(restore).not.toHaveBeenCalled();
		if (choice === 'session') resetSession();
		else if (choice === 'cancel') draft.cancel();
		else draft.decide(choice);
		expect(await leaving).toBe(choice === 'discard');
		expect(restore).toHaveBeenCalledTimes(choice === 'stay' ? 1 : 0);
		if (choice === 'stay') expect(draft.template).toEqual(moved(1));
		else expect(draft.active).toBe(false);
	}
);

it('возврат в поле к исходному договору HTML с CRLF не создаёт запись', async () => {
	const { draft } = open();
	const original = '  <p>Первые</p>\r\nВторые\r\n';
	getSettings.mockResolvedValueOnce({ issue_terms: original, issue_terms_formatted: false });
	await draft.begin([0], 'issue');
	draft.stageTerms({ group: 'issue', value: { text: 'Другой', formatted: false } });
	draft.stageTerms({
		group: 'issue',
		value: { text: '  <p>Первые</p>\nВторые\n', formatted: false }
	});
	expect(draft.terms?.value.text).toBe(original);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(updateSettings).not.toHaveBeenCalled();
});

it('отмена или отказ при обновлении списка бланков не открывает договор поздним ответом', async () => {
	const { draft } = open();
	const gate = Promise.withResolvers<boolean>();
	getSettings.mockResolvedValue({ issue_terms: 'Сохранено', issue_terms_formatted: false });
	const pending = draft.begin([0], 'issue', () => gate.promise);
	await vi.runAllTimersAsync();
	expect(draft.starting).toBe(true);
	draft.cancel();
	gate.resolve(true);
	expect(await pending).toBe(false);
	expect(await draft.begin([0], 'issue', async () => false)).toBe(false);
	expect(getSettings).not.toHaveBeenCalled();
	expect(draft.active).toBe(false);
	expect(await draft.begin([0], 'issue', async () => true)).toBe(true);
	expect(draft.terms?.value.text).toBe('Сохранено');
});

it('исходный блок принадлежит одной правке и сохраняется при изменении пути и оформления', async () => {
	const { draft } = open();
	await draft.begin([0]);
	expect(draft.originBlock).toEqual(original.blocks[0]);
	const next = moved(3);
	next.blocks.unshift(structuredClone(next.blocks[0]!));
	draft.stage(next, [1]);
	expect(draft.originBlock).toEqual(original.blocks[0]);
	draft.cancel();
	expect(draft.originBlock).toBeUndefined();
});

it('поля пустой страницы сохраняются одним шагом после проверки без фиктивного блока', async () => {
	const empty = { ...original, blocks: [] };
	const { api, draft } = open(empty);
	const updated = {
		...empty,
		page: { ...empty.page, margins_mm: { ...empty.page.margins_mm, top: 7.5, bottom: 3 } }
	};
	expect(await draft.beginPage()).toBe(true);
	expect(draft.path).toBeNull();
	draft.stage(updated);
	await vi.advanceTimersByTimeAsync(1500);
	expect(draft.template).toEqual(updated);
	expect(ed.template).toEqual(empty);
	expect(await draft.confirm()).toBe(false);
	expect(api.saveTemplate).not.toHaveBeenCalled();
	draft.cancel();
	expect(draft.template).toEqual(empty);
	expect(await draft.beginPage()).toBe(true);
	draft.stage(updated);
	draft.validate(draft.revision, true);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, updated, initial.version);
	expect(ed.selected).toBe('page');
	ed.undo();
	expect(ed.template).toEqual(empty);
});

it('ошибка ввода во время подготовки блокирует подтверждение до исправления', async () => {
	const { draft } = open();
	const pending = Promise.withResolvers<boolean>();
	vi.spyOn(ed, 'flush').mockImplementationOnce(() => pending.promise);
	const started = draft.beginPage();
	const field = Symbol();
	draft.invalidField(field, true);
	pending.resolve(true);
	expect(await started).toBe(true);
	draft.validate(draft.revision, true);
	expect(draft.canConfirm).toBe(false);
	draft.invalidField(field, false);
	expect(draft.canConfirm).toBe(true);
});

it('после возврата права сохранение предыдущей правки повторяет только явная команда', async () => {
	const { api, draft, refreshAccess } = open();
	api.saveTemplate.mockRejectedValueOnce(denied);
	ed.edit(moved(2), 'typing');
	const pending = draft.beginMargins([0]);
	const next = {
		...moved(2),
		page: { ...original.page, margins_mm: { ...original.page.margins_mm, top: 8.5 } }
	};
	draft.stage(next);
	expect(await pending).toBe(false);
	await vi.advanceTimersByTimeAsync(2000);
	expect(refreshAccess).toHaveBeenCalledOnce();
	expect(ed.canEdit).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledExactlyOnceWith(kind, moved(2), 4);
	expect(draft.template).toEqual(next);
	draft.validate(draft.revision, true);
	expect(draft.canConfirm).toBe(false);
	expect(await draft.retrySave()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledTimes(2);
	expect(api.saveTemplate).toHaveBeenLastCalledWith(kind, moved(2), 4);
	expect(draft.canConfirm).toBe(true);
	expect(await draft.confirm()).toBe(true);
	expect(api.saveTemplate).toHaveBeenCalledTimes(3);
	expect(api.saveTemplate).toHaveBeenLastCalledWith(kind, next, 5);
});

it('ответ отменённой подготовки полей не включает подтверждение следующего черновика', async () => {
	const { draft } = open();
	const first = Promise.withResolvers<boolean>(),
		second = Promise.withResolvers<boolean>();
	vi.spyOn(ed, 'flush')
		.mockImplementationOnce(() => first.promise)
		.mockImplementationOnce(() => second.promise);
	const previous = draft.beginPage();
	draft.stage(moved(3));
	draft.cancel();
	const current = draft.beginMargins([0]);
	draft.stage(moved(5));
	draft.validate(draft.revision, true);
	first.resolve(true);
	expect(await previous).toBe(false);
	expect(draft.starting).toBe(true);
	expect(draft.canConfirm).toBe(false);
	second.resolve(true);
	expect(await current).toBe(true);
	expect(draft.template).toEqual(moved(5));
	expect(draft.canConfirm).toBe(true);
});
