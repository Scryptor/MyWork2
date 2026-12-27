// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { createDocumentTerms } from './document-terms.svelte.js';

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

afterEach(() => vi.resetAllMocks());

const initial = { text: '  <p>Текст</p>\r\n', formatted: false };
const next = { text: 'Моя версия', formatted: true };

it('до подтверждения и после отмены не пишет, отправляет только выбранную группу с точным исходным текстом', async () => {
	const draft = createDocumentTerms('issue', initial);
	draft.preview(next);
	expect(draft.value).toEqual(next);
	expect(updateSettings).not.toHaveBeenCalled();
	draft.cancel();
	expect(draft.value).toEqual(initial);
	expect(await draft.save()).toBe(true);
	expect(updateSettings).not.toHaveBeenCalled();
	draft.preview(next);
	updateSettings.mockResolvedValueOnce({ issue_terms: next.text, issue_terms_formatted: true });
	expect(await draft.save()).toBe(true);
	expect(await draft.save()).toBe(true);
	expect(updateSettings).toHaveBeenCalledExactlyOnceWith({
		issue_terms: 'Моя версия',
		issue_terms_guard: { expected: initial, formatted: true }
	});
});

it('конфликт сохраняет черновик, не даёт молча заменить чужой текст', async () => {
	const draft = createDocumentTerms('issue', initial);
	updateSettings.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Текст изменён', null));
	getSettings.mockResolvedValueOnce({ issue_terms: 'Чужой текст', issue_terms_formatted: true });
	draft.preview(next);
	expect(await draft.save()).toBe(false);
	expect(draft.value).toEqual(next);
	expect(draft.conflict).toEqual({ text: 'Чужой текст', formatted: true });
	expect(await draft.save()).toBe(false);
	expect(updateSettings).toHaveBeenCalledTimes(1);
});

it('повтор после обрыва сохраняет исходную пару, повторное подтверждение во время запроса не дублирует запись', async () => {
	const draft = createDocumentTerms('intake', initial);
	updateSettings.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
	draft.preview(next);
	expect(await draft.save()).toBe(false);
	expect(draft.error?.message).toBe('Нет связи');
	const response = Promise.withResolvers<object>();
	updateSettings.mockReturnValueOnce(response.promise);
	const first = draft.save();
	const second = draft.save();
	response.resolve({ intake_terms: next.text, intake_terms_formatted: true });
	expect(await first).toBe(true);
	expect(await second).toBe(true);
	expect(updateSettings).toHaveBeenCalledTimes(2);
	expect(updateSettings).toHaveBeenLastCalledWith({
		intake_terms: 'Моя версия',
		intake_terms_guard: { expected: initial, formatted: true }
	});
});

it('отмена после отказа убирает ошибку и не повторяет запись', async () => {
	const draft = createDocumentTerms('issue', initial);
	updateSettings.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
	draft.preview(next);
	expect(await draft.save()).toBe(false);
	expect(draft.error?.message).toBe('Нет связи');
	draft.cancel();
	expect(draft.value).toEqual(initial);
	expect(draft.error).toBeNull();
	expect(updateSettings).toHaveBeenCalledTimes(1);
});

it('снимки исходной и отправленной пары не меняются при правке входных объектов', async () => {
	const original = { ...initial };
	const draft = createDocumentTerms('issue', original);
	original.text = 'Изменение после открытия';
	draft.value.text = 'Изменение прочитанной пары';
	draft.cancel();
	expect(draft.value).toEqual(initial);

	const first = { ...next };
	const response = Promise.withResolvers<object>();
	updateSettings.mockReturnValueOnce(response.promise);
	draft.preview(first);
	const writing = draft.save();
	first.text = 'Во время записи';
	first.formatted = false;
	draft.value.text = 'После отправки';
	response.resolve({ issue_terms: next.text, issue_terms_formatted: true });
	expect(await writing).toBe(true);
	expect(draft.value).toEqual(next);
	expect(updateSettings).toHaveBeenCalledExactlyOnceWith({
		issue_terms: next.text,
		issue_terms_guard: { expected: initial, formatted: true }
	});
	draft.preview(first);
	updateSettings.mockResolvedValueOnce({ issue_terms: first.text, issue_terms_formatted: false });
	expect(await draft.save()).toBe(true);
	expect(updateSettings).toHaveBeenLastCalledWith({
		issue_terms: first.text,
		issue_terms_guard: { expected: next, formatted: false }
	});
});

it('после потери ответа сверяет исходную пару с сервером при возврате к ней', async () => {
	const draft = createDocumentTerms('issue', initial);
	const formatted = { ...initial, formatted: true };
	updateSettings.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
	draft.preview(formatted);
	expect(await draft.save()).toBe(false);
	updateSettings.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет права', null));
	draft.preview(next);
	expect(await draft.save()).toBe(false);
	updateSettings.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Текст изменён', null));
	getSettings.mockResolvedValueOnce({ issue_terms: formatted.text, issue_terms_formatted: true });
	draft.preview(initial);
	expect(await draft.save()).toBe(false);
	expect(draft.conflict).toEqual(formatted);
	expect(draft.value).toEqual(initial);
	expect(updateSettings).toHaveBeenLastCalledWith({
		issue_terms: initial.text,
		issue_terms_guard: { expected: initial, formatted: false }
	});
});

it('после 422 возврат к исходным условиям без обрыва не требует новой записи', async () => {
	const draft = createDocumentTerms('issue', initial);
	updateSettings.mockRejectedValueOnce(new ApiError(422, 'validation', 'Отказ', null));
	draft.preview(next);
	expect(await draft.save()).toBe(false);
	draft.preview(initial);
	expect(await draft.save()).toBe(true);
	expect(updateSettings).toHaveBeenCalledTimes(1);
});
