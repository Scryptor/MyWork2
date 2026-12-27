import { render, screen, fireEvent } from '@testing-library/svelte';
import { ru } from '#lib/i18n/ru.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Block } from '$api/Block';
import type { CodeDiagnostic } from '$api/CodeDiagnostic';
import type { DocumentPages } from '$api/DocumentPages';
import { ApiError } from '#lib/api/client.js';
import { editorOf, templateOf } from './editor-fixtures.test-helper.js';
import TemplatePreview from './TemplatePreview.svelte';

const previewTemplate = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/document-templates.js', async (original) => ({
	...(await original<typeof import('#lib/api/document-templates.js')>()),
	previewTemplate
}));

afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
	previewTemplate.mockReset();
});

const code = (s: string): Block => ({ copies: 'both', body: { type: 'typst_code', code: s } });
const PAGES: DocumentPages = {
	layout: 'one_per_page',
	barcode_text_only: false,
	checklist_version: null,
	qr_min_size_mm: null,
	standard_fallback: false,
	dpi: 96,
	width_mm: 210,
	height_mm: 297,
	pages: []
};

const codeError = (diagnostics: CodeDiagnostic[]) =>
	new ApiError(422, 'validation', 'Ошибка в своём Typst-коде', {
		code: 'validation',
		message: 'Ошибка в своём Typst-коде',
		fields: [{ field: 'blocks.0.code', code: 'typst_error', message: 'Ошибка в своём Typst-коде' }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics
	});

describe('TemplatePreview: the errors of own code', () => {
	it('повтор после обрыва показывает тот же шаблон без правки', async () => {
		vi.useFakeTimers();
		const revokeObjectURL = vi.fn();
		vi.stubGlobal('URL', { createObjectURL: () => 'blob:act', revokeObjectURL });
		previewTemplate
			.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет сети', null))
			.mockResolvedValueOnce({ ...PAGES, pages: ['iVBORw0KGgo='] });
		const template = templateOf('intake_act', []);
		const { unmount } = render(TemplatePreview, { kind: 'intake_act', template, orderId: 7 });
		await vi.advanceTimersByTimeAsync(400);
		expect(screen.getByText('Нет сети')).toBeVisible();
		await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		await vi.advanceTimersByTimeAsync(400);
		expect(previewTemplate).toHaveBeenCalledTimes(2);
		for (const [kind, body] of previewTemplate.mock.calls) {
			expect(kind).toBe('intake_act');
			expect(body).toMatchObject({ template, order_id: 7 });
		}
		expect(previewTemplate.mock.calls[1]![1]).toEqual(previewTemplate.mock.calls[0]![1]);
		expect(screen.queryByText('Нет сети')).toBeNull();
		const image = screen.getByRole('img', { name: 'Страница 1 из 1' });
		expect(image).toBeVisible();
		expect(image).toHaveAttribute('src', 'blob:act');
		unmount();
		expect(revokeObjectURL).toHaveBeenCalledExactlyOnceWith('blob:act');
	});

	it('повреждённая страница завершает загрузку и допускает повтор', async () => {
		vi.useFakeTimers();
		previewTemplate.mockResolvedValueOnce({ ...PAGES, pages: ['%%%'] });
		render(TemplatePreview, {
			kind: 'intake_act',
			template: templateOf('intake_act', []),
			orderId: null
		});
		await vi.advanceTimersByTimeAsync(400);
		const message = screen.getByText(ru.print.pagesFailed);
		expect(message.closest('[aria-busy]')).toHaveAttribute('aria-busy', 'false');
		expect(screen.getByRole('button', { name: 'Повторить' })).toBeEnabled();
	});
	it('a code error fills the diagnostics of the editor; a preview drawn or failed otherwise empties them', async () => {
		vi.useFakeTimers();
		const first = templateOf('intake_act', [code('#v("order.number")\n#foo')]);
		const editor = editorOf(first);
		expect(editor.diagnostics).toEqual([]);
		const diagnostics: CodeDiagnostic[] = [
			{ place: { block: [0], line: 2, column: 2 }, message: 'unknown variable: foo', hints: [] }
		];
		previewTemplate.mockRejectedValueOnce(codeError(diagnostics));
		const { rerender } = render(TemplatePreview, {
			kind: 'intake_act',
			template: first,
			orderId: null,
			ondiagnostics: (d: readonly CodeDiagnostic[]) => (editor.diagnostics = d)
		});
		await vi.advanceTimersByTimeAsync(400);
		expect(editor.diagnostics).toEqual(diagnostics);
		expect(screen.queryByRole('button', { name: 'Повторить' })).toBeNull();
		// Over the preview: the block, the line and the column, once.
		expect(
			screen.getByText('Typst-код · #v("order.number") · строка 2, знак 2: unknown variable: foo')
		).toBeInTheDocument();

		// The code fixed: the preview is drawn, no error is left to mark.
		previewTemplate.mockResolvedValueOnce(PAGES);
		await rerender({ template: templateOf('intake_act', [code('#v("order.number")')]) });
		await vi.advanceTimersByTimeAsync(400);
		expect(editor.diagnostics).toEqual([]);

		// Another error, then no connection: the marks do not stay on code they may no longer fit.
		previewTemplate.mockRejectedValueOnce(codeError(diagnostics));
		await rerender({ template: templateOf('intake_act', [code('#foo\n#foo')]) });
		await vi.advanceTimersByTimeAsync(400);
		expect(editor.diagnostics).toEqual(diagnostics);
		previewTemplate.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
		await rerender({ template: templateOf('intake_act', [code('#bar')]) });
		await vi.advanceTimersByTimeAsync(400);
		expect(editor.diagnostics).toEqual([]);
	});
});

it('показывает размер QR-кода и убирает совет после исправления, сохраняя предупреждение о штрихкоде', async () => {
	vi.useFakeTimers();
	const barcode = { ...PAGES, barcode_text_only: true };
	previewTemplate.mockResolvedValueOnce({ ...barcode, qr_min_size_mm: 22 });
	const sticker = (size_mm: number) =>
		templateOf('sticker', [
			{
				copies: 'both',
				body: {
					type: 'qr',
					link: 'https://example.test/status',
					size_mm,
					caption: '',
					align: 'center'
				}
			}
		]);
	const { rerender } = render(TemplatePreview, {
		kind: 'sticker',
		template: sticker(10),
		orderId: null
	});
	await vi.advanceTimersByTimeAsync(400);
	expect(screen.getByText(/Штрихкод не помещается/)).toBeInTheDocument();
	expect(
		screen.getByText(/QR-код может не считываться.*22 мм.*сократите ссылку/)
	).toBeInTheDocument();

	previewTemplate.mockResolvedValueOnce(barcode);
	await rerender({ template: sticker(22) });
	await vi.advanceTimersByTimeAsync(400);
	expect(screen.queryByText(/QR-код может не считываться/)).toBeNull();
	expect(screen.getByText(/Штрихкод не помещается/)).toBeInTheDocument();
});

it('warns about a text-only barcode and clears the warning on a new preview', async () => {
	vi.useFakeTimers();
	previewTemplate.mockResolvedValueOnce({ ...PAGES, barcode_text_only: true });
	const template = templateOf('cell_sticker', []);
	const { rerender } = render(TemplatePreview, { kind: 'cell_sticker', template, orderId: null });
	await vi.advanceTimersByTimeAsync(400);
	expect(screen.getByText(/Штрихкод не помещается/)).toBeInTheDocument();
	previewTemplate.mockResolvedValueOnce(PAGES);
	await rerender({ template: { ...template, font_size_pt: 10 } });
	await vi.advanceTimersByTimeAsync(400);
	expect(screen.queryByText(/Штрихкод не помещается/)).toBeNull();
});

it('подтверждает только загруженные страницы текущей ревизии и отклоняет старую картинку и ошибку', async () => {
	vi.useFakeTimers();
	let id = 0;
	vi.stubGlobal('URL', { createObjectURL: () => 'blob:act' + ++id, revokeObjectURL: vi.fn() });
	const onvalidate = vi.fn();
	const template = templateOf('intake_act', []);
	const termsDraft = { group: 'issue' as const, value: { text: 'Мои условия', formatted: true } };
	const pages = { ...PAGES, pages: ['iVBORw0KGgo=', 'iVBORw0KGgo='] };
	previewTemplate
		.mockResolvedValueOnce(pages)
		.mockResolvedValueOnce(pages)
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет права', null));
	const { rerender } = render(TemplatePreview, {
		kind: 'intake_act',
		template,
		orderId: null,
		revision: 1,
		termsDraft,
		onvalidate
	});
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate.mock.calls[0]![1].terms_draft).toEqual(termsDraft);
	const old = screen.getAllByRole('img');
	await fireEvent.load(old[0]!);
	expect(onvalidate).not.toHaveBeenCalledWith(1, true);
	await rerender({ revision: 2, termsDraft: null });
	await fireEvent.load(old[1]!);
	expect(onvalidate).not.toHaveBeenCalledWith(2, true);
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate.mock.calls[1]![1]).not.toHaveProperty('terms_draft');
	const current = screen.getAllByRole('img');
	await fireEvent.load(current[0]!);
	expect(onvalidate).not.toHaveBeenCalledWith(2, true);
	await fireEvent.load(current[1]!);
	expect(onvalidate).toHaveBeenLastCalledWith(2, true);
	await rerender({ revision: 3 });
	await vi.advanceTimersByTimeAsync(400);
	expect(onvalidate).toHaveBeenLastCalledWith(3, false, expect.objectContaining({ status: 403 }));
});
