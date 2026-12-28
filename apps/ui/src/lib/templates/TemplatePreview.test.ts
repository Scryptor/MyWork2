import { createRawSnippet } from 'svelte';
import type { EditorPage } from '$api/EditorPage';
import { render, screen, fireEvent } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { ru } from '#lib/i18n/ru.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Block } from '$api/Block';
import type { CodeDiagnostic } from '$api/CodeDiagnostic';
import type { DocumentPages } from '$api/DocumentPages';
import { ApiError } from '#lib/api/client.js';
import { editorOf, templateOf } from './editor-fixtures.test-helper.js';
import SheetConfirmation from './SheetConfirmation.svelte';
import TemplatePreview from './TemplatePreview.svelte';
import { createSheetDraft } from './sheet-draft.svelte.js';

const previewTemplate = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/document-templates.js', async (original) => ({
	...(await original<typeof import('#lib/api/document-templates.js')>()),
	previewTemplate
}));

beforeEach(() => {
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
});

afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
	previewTemplate.mockReset();
});

const code = (s: string): Block => ({ copies: 'both', body: { type: 'typst_code', code: s } });
const PAGES: DocumentPages = {
	layout: 'one_per_page',
	barcode_text_only: false,
	split_acts: 0,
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
	it('при превышении срока показывает причину от сервера и строит исправленный код', async () => {
		const { finish } = pngs();
		const reason = 'Свой Typst-код строится дольше 5 секунд — проверьте циклы';
		previewTemplate
			.mockRejectedValueOnce(
				new ApiError(422, 'validation', 'Проверьте введённые данные', {
					code: 'validation',
					message: 'Проверьте введённые данные',
					fields: [{ field: 'template', code: 'code_timeout', message: reason }],
					current_version: null,
					permission: null,
					retry_after_secs: null,
					diagnostics: []
				})
			)
			.mockResolvedValueOnce({ ...PAGES, pages: ['iVBORw0KGgo='] });
		const { rerender } = render(TemplatePreview, {
			kind: 'intake_act',
			template: templateOf('intake_act', [code('#long_job()')]),
			orderId: null
		});
		await vi.advanceTimersByTimeAsync(400);
		expect(screen.getByRole('alert')).toHaveTextContent(reason);
		expect(screen.queryByRole('img')).toBeNull();
		const fixed = templateOf('intake_act', [code('#v("order.number")')]);
		await rerender({ template: fixed });
		await vi.advanceTimersByTimeAsync(400);
		await finish(0);
		expect(previewTemplate.mock.calls[1]![1].template).toEqual(fixed);
		expect(screen.queryByRole('alert')).toBeNull();
		expect(screen.getByRole('img', { name: 'Страница 1 из 1' })).toBeVisible();
	});

	it('повтор после обрыва показывает тот же шаблон без правки', async () => {
		vi.useFakeTimers();
		const revokeObjectURL = vi.fn();
		vi.stubGlobal('URL', { createObjectURL: () => 'blob:act', revokeObjectURL });
		vi.stubGlobal(
			'Image',
			class {
				async decode() {}
			}
		);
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
	const { finish } = pngs();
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
	await finish(0);
	expect(onvalidate).not.toHaveBeenCalledWith(1, true);
	await rerender({ revision: 2, termsDraft: null });
	await finish(1);
	expect(onvalidate).not.toHaveBeenCalledWith(2, true);
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate.mock.calls[1]![1]).not.toHaveProperty('terms_draft');
	await finish(2);
	expect(onvalidate).not.toHaveBeenCalledWith(2, true);
	await finish(3);
	expect(onvalidate).toHaveBeenLastCalledWith(2, true);
	await rerender({ revision: 3 });
	await vi.advanceTimersByTimeAsync(400);
	expect(onvalidate).toHaveBeenLastCalledWith(3, false, expect.objectContaining({ status: 403 }));
});

const signature: Block = {
	copies: 'both',
	body: { type: 'signatures', left: 'Мастер', right: 'Заказчик' }
};
const signed = templateOf('intake_act', [signature]);
const page: EditorPage = {
	width_mm: 210,
	height_mm: 297,
	issues: [],
	regions: [
		{
			role: 'service',
			path: [0],
			part: 'signature_left',
			row: null,
			rect_mm: { x: 21, y: 10, width: 84, height: 15 }
		}
	]
};
const response = (...maps: EditorPage[]): DocumentPages => ({
	...PAGES,
	pages: maps.map(() => 'iVBORw0KGgo='),
	editor_pages: maps
});

function pngs() {
	vi.useFakeTimers();
	let id = 0;
	const revokeObjectURL = vi.fn();
	vi.stubGlobal('URL', { createObjectURL: () => 'blob:act' + ++id, revokeObjectURL });
	const images: {
		decoded: ReturnType<typeof Promise.withResolvers<void>>;
		naturalWidth: number;
		naturalHeight: number;
	}[] = [];
	vi.stubGlobal(
		'Image',
		class {
			naturalWidth = 794;
			naturalHeight = 1123;
			decoded = Promise.withResolvers<void>();
			decode() {
				images.push(this);
				return this.decoded.promise;
			}
		}
	);
	return {
		images,
		revokeObjectURL,
		async finish(i: number, success = true) {
			expect(images, 'Проверяем загрузку PNG до показа карты').toHaveProperty(String(i));
			if (success) images[i]!.decoded.resolve();
			else images[i]!.decoded.reject(new Error('PNG'));
			await vi.advanceTimersByTimeAsync(0);
		}
	};
}

const interactive = () => ({
	kind: 'intake_act' as const,
	template: signed,
	orderId: null,
	revision: 1,
	onvalidate: vi.fn(),
	onselect: vi.fn()
});

it('показывает перенос и число листов в актуальном образце без запрета правок', async () => {
	const { finish } = pngs();
	const props = interactive();
	previewTemplate
		.mockResolvedValueOnce({ ...response(page, page), layout: 'two_across', split_acts: 1 })
		.mockResolvedValueOnce(response(page));
	const { rerender } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	await finish(1);
	expect(screen.getByText(/Два экземпляра не поместились на одном листе.*Листов 2/)).toBeVisible();
	expect(props.onvalidate).toHaveBeenLastCalledWith(1, true);
	await rerender({ revision: 2 });
	await vi.advanceTimersByTimeAsync(400);
	await finish(2);
	expect(screen.queryByText(/Два экземпляра не поместились/)).toBeNull();
});

it('late_preview_cannot_replace_current', async () => {
	const { finish, revokeObjectURL } = pngs();
	const props = interactive();
	const later = { ...page, regions: [{ ...page.regions[0]!, part: 'signature_right' as const }] };
	previewTemplate
		.mockResolvedValueOnce(response(page))
		.mockResolvedValueOnce(response(later))
		.mockResolvedValueOnce(response(page))
		.mockResolvedValueOnce(response(page));
	const { rerender, unmount } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate.mock.calls[0]![1]).toHaveProperty('include_regions', true);
	await rerender({ revision: 2 });
	await vi.advanceTimersByTimeAsync(400);
	await finish(1);
	await finish(0);
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act2');
	expect(screen.queryAllByRole('button', { name: /Подпись слева/ })).toHaveLength(0);
	await fireEvent.click(screen.getByRole('button', { name: /Подпись справа/ }));
	expect(props.onselect).toHaveBeenCalledWith(later.regions[0], 2);
	expect(props.onvalidate).not.toHaveBeenCalledWith(1, true);
	expect(props.onvalidate).toHaveBeenLastCalledWith(2, true);
	// Выбор другого заказа сам по себе не увеличивает ревизию черновика.
	await rerender({ orderId: 7 });
	expect(screen.queryAllByRole('button', { name: /Подпись/ })).toHaveLength(0);
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act2');
	expect(props.onvalidate).toHaveBeenLastCalledWith(2, 'pending');
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate.mock.calls[2]![1]).toHaveProperty('order_id', 7);
	await rerender({ orderId: null, revision: 3 });
	await finish(2, false);
	expect(screen.queryByText(ru.print.pagesFailed)).toBeNull();
	expect(props.onvalidate).toHaveBeenLastCalledWith(3, 'pending');
	await vi.advanceTimersByTimeAsync(400);
	await finish(3);
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act4');
	expect(screen.getByRole('button', { name: /Подпись слева/ })).toBeVisible();
	expect(props.onvalidate).toHaveBeenLastCalledWith(3, true);
	unmount();
	expect(revokeObjectURL.mock.calls.flat().sort()).toEqual([
		'blob:act1',
		'blob:act2',
		'blob:act3',
		'blob:act4'
	]);
});

it('при ошибке на второй странице оставляет прежний лист без кнопок и восстанавливает обе страницы после повтора', async () => {
	const { images, finish } = pngs();
	const props = interactive();
	const second: EditorPage = { ...page, width_mm: 105, height_mm: 148.5 };
	previewTemplate.mockResolvedValueOnce(response(page)).mockResolvedValue(response(page, second));
	const { rerender } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	await rerender({ revision: 2 });
	await vi.advanceTimersByTimeAsync(400);
	await finish(1);
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act1');
	await finish(2, false);
	expect(screen.getByText(ru.print.pagesFailed)).toBeVisible();
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act1');
	expect(screen.queryByRole('button', { name: /Подпись/ })).toBeNull();
	expect(props.onvalidate).not.toHaveBeenCalledWith(2, true);
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	await vi.advanceTimersByTimeAsync(400);
	images[4]!.naturalWidth = 397;
	images[4]!.naturalHeight = 561;
	await finish(4);
	await finish(3);
	expect(screen.getAllByRole('img').map((img) => img.getAttribute('src'))).toEqual([
		'blob:act4',
		'blob:act5'
	]);
	const parts = screen.getAllByRole('button', { name: /Подпись/ });
	expect(parts[0]).toHaveStyle({ left: '10%' });
	expect(parts[1]).toHaveStyle({ left: '20%' });
	expect(props.onvalidate).toHaveBeenLastCalledWith(2, true);
});

it.each([
	['нет карты', undefined],
	['лишняя страница', [page, page]],
	['неверная ширина', [{ ...page, width_mm: 200 }]],
	['нулевая высота', [{ ...page, height_mm: 0 }]]
] as const)(
	'если у изображения %s, выбор и подтверждение заблокированы',
	async (_, editor_pages) => {
		const { finish } = pngs();
		const props = interactive();
		previewTemplate.mockResolvedValue({ ...response(page), editor_pages });
		render(TemplatePreview, props, { wrapper: Tooltip.Provider });
		await vi.advanceTimersByTimeAsync(400);
		await finish(0);
		expect(screen.getByRole('img')).toBeVisible();
		expect(screen.queryByRole('button', { name: /Подпись/ })).toBeNull();
		expect(screen.getByText(/области.*Блоки/i)).toBeVisible();
		expect(props.onvalidate).not.toHaveBeenCalledWith(1, true);
	}
);

it.each(['region_limit', 'ambiguous'] as const)(
	'при %s недоступные части можно найти в списке',
	async (code) => {
		const { finish } = pngs();
		const props = interactive();
		previewTemplate.mockResolvedValue(response({ ...page, issues: [{ code, path: [0] }] }));
		render(TemplatePreview, props, { wrapper: Tooltip.Provider });
		await vi.advanceTimersByTimeAsync(400);
		await finish(0);
		expect(screen.getByText(/Блоки/)).toBeVisible();
		expect(screen.queryAllByRole('button', { name: /Подпись/ })).toHaveLength(0);
	}
);

it('отказ сервера после смены заказа блокирует старую карту и галочку, повтор возвращает доступ', async () => {
	const { finish } = pngs();
	const props = interactive();
	previewTemplate
		.mockResolvedValueOnce(response(page))
		.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет доступа', null))
		.mockResolvedValueOnce(response(page));
	const { rerender } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	await rerender({ orderId: 33 });
	await vi.advanceTimersByTimeAsync(400);
	expect(screen.getByText('Нет доступа')).toBeVisible();
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act1');
	expect(screen.queryByRole('button', { name: /Подпись/ })).toBeNull();
	expect(props.onvalidate).toHaveBeenLastCalledWith(
		1,
		false,
		expect.objectContaining({ status: 403 })
	);
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	await vi.advanceTimersByTimeAsync(400);
	await finish(1);
	expect(screen.getByRole('button', { name: /Подпись/ })).toBeVisible();
	expect(props.onvalidate).toHaveBeenLastCalledWith(1, true);
});

it('для сравнения версий доступен масштаб, без карт и выбора на образцах', async () => {
	const { finish } = pngs();
	previewTemplate.mockResolvedValue(response(page));
	render(
		TemplatePreview,
		{ kind: 'intake_act', template: signed, orderId: null, zoomable: true },
		{ wrapper: Tooltip.Provider }
	);
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate.mock.calls[0]![1]).not.toHaveProperty('include_regions');
	await finish(0);
	expect(screen.queryByRole('button', { name: /Подпись/ })).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Увеличить' }));
	await fireEvent.click(screen.getByRole('button', { name: 'Уменьшить' }));
	await fireEvent.click(screen.getByRole('button', { name: 'Вписать' }));
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate).toHaveBeenCalledTimes(1);
});

it('наклейка не получает ни карты, ни черновика условий', async () => {
	const { finish } = pngs();
	previewTemplate.mockResolvedValue(response(page));
	render(TemplatePreview, {
		...interactive(),
		kind: 'sticker',
		template: templateOf('sticker', []),
		termsDraft: { group: 'issue', value: { text: 'Условия', formatted: true } }
	});
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate.mock.calls[0]![1]).not.toHaveProperty('include_regions');
	expect(previewTemplate.mock.calls[0]![1]).not.toHaveProperty('terms_draft');
	await finish(0);
	expect(screen.queryByRole('button', { name: /Подпись/ })).toBeNull();
});

it('не совмещает лист с картой при расхождении с размером первой страницы в ответе', async () => {
	const { finish } = pngs();
	const props = interactive();
	previewTemplate
		.mockResolvedValueOnce(response(page))
		.mockResolvedValueOnce({ ...response(page), width_mm: 297 });
	const { rerender } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	await rerender({ revision: 2 });
	await vi.advanceTimersByTimeAsync(400);
	await finish(1);
	expect(screen.getByText(/области.*Блоки/i)).toBeVisible();
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act1');
	expect(screen.queryByRole('button', { name: /Подпись/ })).toBeNull();
	expect(props.onvalidate).not.toHaveBeenCalledWith(2, true);
});

it('на старом движке без decode дожидается загрузки, прежде чем отобразить лист', async () => {
	const { revokeObjectURL } = pngs();
	let ready!: () => void;
	vi.stubGlobal(
		'Image',
		class {
			onload?: () => void;
			set src(_: string) {
				ready = () => this.onload?.();
			}
		}
	);
	previewTemplate.mockResolvedValueOnce(response(page));
	const { unmount } = render(TemplatePreview, {
		kind: 'intake_act',
		template: signed,
		orderId: null
	});
	await vi.advanceTimersByTimeAsync(400);
	expect(screen.queryByRole('img')).toBeNull();
	ready();
	await vi.advanceTimersByTimeAsync(0);
	expect(screen.getByRole('img')).toBeVisible();
	expect(screen.queryByRole('button', { name: /Подпись/ })).toBeNull();
	unmount();
	expect(revokeObjectURL).toHaveBeenCalledExactlyOnceWith('blob:act1');
});

it('закрытие редактора во время загрузки PNG освобождает все адреса и не подтверждает правку', async () => {
	const { finish, revokeObjectURL } = pngs();
	const props = interactive();
	previewTemplate.mockResolvedValueOnce(response(page, page));
	const { unmount } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	unmount();
	await finish(1);
	expect(props.onvalidate).not.toHaveBeenCalledWith(1, true);
	expect(revokeObjectURL.mock.calls.flat().sort()).toEqual(['blob:act1', 'blob:act2']);
});

it('обрыв связи с прежним заказом не отменяет проверку вернувшегося образца при той же ревизии', async () => {
	const { finish } = pngs();
	const props = interactive();
	const delayed = Promise.withResolvers<DocumentPages>();
	previewTemplate.mockReturnValueOnce(delayed.promise).mockResolvedValueOnce(response(page));
	const { rerender } = render(
		TemplatePreview,
		{ ...props, orderId: 7 },
		{ wrapper: Tooltip.Provider }
	);
	await vi.advanceTimersByTimeAsync(400);
	await rerender({ orderId: null });
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate).toHaveBeenCalledTimes(1);
	delayed.reject(new ApiError(403, 'forbidden', 'Прежний отказ', null));
	await vi.advanceTimersByTimeAsync(0);
	expect(previewTemplate).toHaveBeenCalledTimes(2);
	await finish(0);
	expect(props.onvalidate).toHaveBeenLastCalledWith(1, true);
	expect(props.onvalidate).not.toHaveBeenCalledWith(1, false, expect.anything());
	expect(screen.queryByText('Прежний отказ')).toBeNull();
	expect(screen.getByRole('button', { name: /Подпись/ })).toBeVisible();
});

it('фильтр экземпляра оставляет только допустимую роль, неверные пути и прямоугольники недоступны', async () => {
	const { finish } = pngs();
	const props = interactive();
	const service = page.regions[0]!;
	const client = { ...service, role: 'client' as const };
	const template = templateOf('intake_act', [{ ...signature, copies: 'client' }]);
	previewTemplate.mockResolvedValueOnce(
		response({
			...page,
			regions: [
				service,
				client,
				{ ...client, path: [9] },
				{ ...client, part: 'label', row: 1 },
				{ ...client, rect_mm: { ...client.rect_mm, x: -40 } }
			]
		})
	);
	render(TemplatePreview, { ...props, template, selected: service }, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	const button = screen.getByRole('button', { name: /Подпись/, pressed: true });
	expect(button).toHaveAccessibleName(/клиента/);
	expect(screen.queryAllByRole('button', { name: /сервиса/ })).toHaveLength(0);
	await fireEvent.click(button);
	expect(props.onselect).toHaveBeenCalledWith(client, 1);
});

it('масштаб не меняет образец, новый заказ убирает команды скрытой части', async () => {
	const { finish } = pngs();
	const props = interactive();
	const actions = createRawSnippet(() => ({ render: () => '<button>Править на листе</button>' }));
	previewTemplate
		.mockResolvedValueOnce(response(page))
		.mockResolvedValueOnce(response({ ...page, regions: [] }));
	const { rerender } = render(
		TemplatePreview,
		{ ...props, selected: page.regions[0], actions },
		{ wrapper: Tooltip.Provider }
	);
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	await fireEvent.click(screen.getByRole('button', { name: 'Увеличить' }));
	await vi.advanceTimersByTimeAsync(1000);
	expect(previewTemplate).toHaveBeenCalledOnce();
	expect(screen.getByRole('button', { name: 'Править на листе' })).toBeVisible();
	await rerender({ orderId: 7 });
	expect(screen.queryByRole('button', { name: 'Править на листе' })).toBeNull();
	await vi.advanceTimersByTimeAsync(400);
	await finish(1);
	expect(screen.queryByRole('button', { name: 'Править на листе' })).toBeNull();
});

it('если сервер не ответил за две минуты, повтор проверяет тот же черновик без поздней подмены', async () => {
	const { finish, images } = pngs();
	const lost = Promise.withResolvers<DocumentPages>();
	const props = interactive();
	previewTemplate
		.mockResolvedValueOnce(response(page))
		.mockReturnValueOnce(lost.promise)
		.mockResolvedValueOnce(response(page));
	const { rerender } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	await rerender({ revision: 2 });
	await vi.advanceTimersByTimeAsync(400);
	const signal = previewTemplate.mock.calls[1]![2] as AbortSignal;
	await vi.advanceTimersByTimeAsync(119999);
	expect(signal.aborted).toBe(false);
	expect(screen.queryByRole('button', { name: 'Повторить' })).toBeNull();
	await vi.advanceTimersByTimeAsync(1);
	expect(signal.aborted).toBe(true);
	expect(screen.getByText(/Сервер не ответил/)).toBeVisible();
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act1');
	expect(screen.queryByRole('button', { name: /Подпись/ })).toBeNull();
	expect(props.onvalidate).not.toHaveBeenCalledWith(2, true);
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	await vi.advanceTimersByTimeAsync(400);
	expect(previewTemplate.mock.calls[2]![1]).toEqual(previewTemplate.mock.calls[1]![1]);
	await finish(1);
	expect(props.onvalidate).toHaveBeenLastCalledWith(2, true);
	lost.resolve(response(page));
	await vi.advanceTimersByTimeAsync(400);
	expect(images).toHaveLength(2);
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act2');
	expect(screen.queryByRole('alert')).toBeNull();
});

it('при потере ответа очередь дожидается предела и проверяет только последний заказ', async () => {
	const { finish } = pngs();
	const lost = Promise.withResolvers<DocumentPages>();
	const props = interactive();
	previewTemplate.mockReturnValueOnce(lost.promise).mockResolvedValueOnce(response(page));
	const { rerender } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await rerender({ orderId: 10 });
	await vi.advanceTimersByTimeAsync(400);
	await rerender({ orderId: 20 });
	await vi.advanceTimersByTimeAsync(119599);
	expect(previewTemplate.mock.calls[0]![2].aborted).toBe(false);
	expect(previewTemplate).toHaveBeenCalledTimes(1);
	await vi.advanceTimersByTimeAsync(1);
	expect(previewTemplate).toHaveBeenCalledTimes(2);
	expect(previewTemplate.mock.calls[1]![1]).toHaveProperty('order_id', 20);
	expect(screen.queryByRole('alert')).toBeNull();
	await finish(0);
	lost.reject(new Error('Поздний отказ'));
	await vi.advanceTimersByTimeAsync(400);
	expect(props.onvalidate).toHaveBeenLastCalledWith(1, true);
	expect(screen.queryByRole('alert')).toBeNull();
});

it('закрытие до предела ожидания тихо отменяет сетевое чтение и его таймер', async () => {
	pngs();
	const props = interactive();
	const lost = Promise.withResolvers<DocumentPages>();
	previewTemplate.mockReturnValueOnce(lost.promise);
	const { unmount } = render(TemplatePreview, props, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	const signal = previewTemplate.mock.calls[0]![2] as AbortSignal;
	props.onvalidate.mockClear();
	unmount();
	expect(signal.aborted).toBe(true);
	await vi.advanceTimersByTimeAsync(120001);
	expect(vi.getTimerCount()).toBe(0);
	expect(props.onvalidate).not.toHaveBeenCalled();
	expect(previewTemplate).toHaveBeenCalledTimes(1);
});

it('стрелка в фокусе соседней кнопки не сдвигает прежнее выделение', async () => {
	const { finish } = pngs();
	const props = interactive();
	const selected = page.regions[0]!;
	const other = {
		...selected,
		part: 'signature_right' as const,
		rect_mm: { ...selected.rect_mm, x: 110 }
	};
	previewTemplate.mockResolvedValueOnce(response({ ...page, regions: [selected, other] }));
	const editor = editorOf(signed);
	const draft = createSheetDraft(editor);
	const begin = vi.spyOn(draft, 'begin');
	render(TemplatePreview, { ...props, selected, draft }, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	const button = screen.getByRole('button', { name: /Подпись справа/ });
	button.focus();
	await fireEvent.keyDown(button, { key: 'ArrowLeft' });
	expect(begin).not.toHaveBeenCalled();
	expect(button).toHaveFocus();
	draft.dispose();
	editor.dispose();
});

it('движение за верхнее поле не открывает пустой черновик и не оставляет красную рамку', async () => {
	const { finish } = pngs();
	const selected = {
		...page.regions[0]!,
		part: 'graphic' as const,
		rect_mm: { x: 3, y: 3, width: 16, height: 16 }
	};
	const model = templateOf('intake_act', [
		{ copies: 'both', body: { type: 'logo', width_mm: 16, height_mm: 16, align: 'left' } }
	]);
	const editor = editorOf(model);
	const draft = createSheetDraft(editor);
	const begin = vi.spyOn(draft, 'begin');
	editor.select([0], { part: 'graphic', row: null });
	previewTemplate.mockResolvedValueOnce(response({ ...page, regions: [selected] }));
	const { container } = render(
		TemplatePreview,
		{
			...interactive(),
			template: model,
			revision: draft.revision,
			selected,
			draft,
			onvalidate: draft.validate
		},
		{ wrapper: Tooltip.Provider }
	);
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	const button = screen.getByRole('button', { name: /Логотип/ });
	button.focus();
	await fireEvent.keyDown(button, { key: 'ArrowUp' });
	await vi.advanceTimersByTimeAsync(0);
	expect(draft.active).toBe(false);
	expect(begin).not.toHaveBeenCalled();
	expect(container.querySelector('svg.invalid')).toBeNull();
	expect(screen.getByText(/Опустите на 0,5 мм/)).toBeVisible();
	expect(previewTemplate).toHaveBeenCalledTimes(1);
	expect(draft.template).toEqual(model);
	await vi.advanceTimersByTimeAsync(6000);
	expect(screen.queryByText(/Опустите на 0,5 мм/)).toBeNull();
	draft.dispose();
	editor.dispose();
});

it.each([
	['overlap', true],
	['outside', true],
	['overlap', false],
	['outside', false]
] as const)(
	'обнаруженный в PNG отказ %s убирает первый жест и освобождает отклонённое изображение · жесты доступны %s',
	async (problem, enabled) => {
		const { finish, revokeObjectURL } = pngs();
		const editor = editorOf(signed);
		const draft = createSheetDraft(editor);
		const selected = page.regions[0]!;
		editor.select([0], { part: selected.part, row: selected.row });
		previewTemplate
			.mockResolvedValueOnce(response(page))
			.mockResolvedValueOnce(response({ ...page, issues: [{ code: problem, path: [0] }] }))
			.mockResolvedValueOnce(response(page));
		const current = () => ({ revision: draft.revision, template: draft.template });
		const { rerender } = render(
			TemplatePreview,
			{ ...interactive(), ...current(), selected, draft, onvalidate: draft.validate },
			{ wrapper: Tooltip.Provider }
		);
		await vi.advanceTimersByTimeAsync(400);
		await finish(0);
		const button = screen.getByRole('button', { name: /Подпись слева/ });
		button.focus();
		await fireEvent.keyDown(button, { key: 'ArrowDown' });
		await vi.advanceTimersByTimeAsync(0);
		expect(draft.active).toBe(true);
		expect(draft.template).not.toEqual(signed);
		await rerender({ ...current(), enabled });
		await vi.advanceTimersByTimeAsync(400);
		await finish(1);
		expect(draft.active).toBe(false);
		expect(draft.template).toEqual(signed);
		expect(screen.getByText(/Возвращено предыдущее положение/)).toBeVisible();
		expect(revokeObjectURL).toHaveBeenCalledWith('blob:act2');
		expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act1');
		await rerender({ ...current(), enabled: true });
		await vi.advanceTimersByTimeAsync(400);
		await finish(2);
		expect(screen.getByText(/Возвращено предыдущее положение/)).toBeVisible();
		expect(screen.getByRole('button', { name: /Подпись слева/ })).toHaveAttribute(
			'aria-pressed',
			'true'
		);
		draft.dispose();
		editor.dispose();
	}
);

const recoveryScenarios = [
	'обновление справки',
	'без вмешательства',
	'выход за край',
	'Остаться',
	'Отменить правку',
	'отмена черновика'
] as const;
it.each(recoveryScenarios)(
	'ошибка 422 шага восстанавливает только актуальный снимок · %s',
	async (scenario) => {
		const { finish } = pngs();
		const selected = page.regions[0]!;
		// Для экземпляра высотой 141,5 мм допустим первый шаг, второй выходит за край.
		const editor = editorOf(
			templateOf('intake_act', [
				{ ...signature, print: { before_mm: 140.7, band: false, keep_next: false } }
			])
		);
		const draft = createSheetDraft(editor);
		editor.select([0], { part: selected.part, row: selected.row });
		expect(await draft.begin([0])).toBe(true);
		const prior = draft.template;
		const error = new ApiError(422, 'validation', 'Не помещается', {
			code: 'validation',
			message: 'Не помещается',
			fields: [{ field: 'blocks.0.print', code: 'no_room', message: 'Уменьшите отступы' }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		});
		previewTemplate
			.mockResolvedValueOnce(response(page))
			.mockRejectedValueOnce(error)
			.mockResolvedValueOnce(response(page));
		const current = () => ({ revision: draft.revision, template: draft.template });
		const { rerender } = render(
			TemplatePreview,
			{ ...interactive(), ...current(), selected, draft, onvalidate: draft.validate },
			{ wrapper: Tooltip.Provider }
		);
		await vi.advanceTimersByTimeAsync(400);
		await finish(0);
		const button = screen.getByRole('button', { name: /Подпись слева/ });
		button.focus();
		await fireEvent.keyDown(button, { key: 'ArrowDown' });
		expect(draft.template).not.toEqual(prior);
		await rerender({ ...current(), enabled: scenario !== 'обновление справки' });
		const sent = current();
		if (scenario === 'выход за край') {
			await fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' });
			expect(draft.placementError).toBeTruthy();
			expect(current()).toEqual(sent);
		}
		const leaving =
			scenario === 'Остаться' || scenario === 'Отменить правку' || scenario === 'отмена черновика'
				? draft.leave()
				: null;
		await vi.advanceTimersByTimeAsync(400);
		if (leaving) {
			expect(draft.asking).toBe(true);
			expect(current()).toEqual(sent);
			expect(previewTemplate).toHaveBeenCalledTimes(2);
			if (scenario === 'отмена черновика') draft.cancel();
			else draft.decide(scenario === 'Остаться' ? 'stay' : 'discard');
			expect(await leaving).toBe(scenario === 'Отменить правку');
			if (scenario !== 'Остаться') {
				expect(draft.active).toBe(false);
				expect(await draft.begin([0])).toBe(true);
				draft.stage(signed);
				await vi.advanceTimersByTimeAsync(900);
				expect(draft.template).toEqual(signed);
				expect(draft.placementError).toBeNull();
				draft.dispose();
				editor.dispose();
				return;
			}
		}
		expect(draft.template).toEqual(prior);
		expect(draft.placementError).toContain('Уменьшите отступы');
		expect(screen.getByText(/Возвращено предыдущее положение/)).toBeVisible();
		expect(draft.canConfirm).toBe(false);
		await rerender({ ...current(), enabled: true });
		expect(screen.queryByRole('button', { name: /Подпись слева/ })).toBeNull();
		await vi.advanceTimersByTimeAsync(400);
		await finish(1);
		expect(screen.getByRole('button', { name: /Подпись слева/ })).toBeVisible();
		expect(draft.canConfirm).toBe(true);
		draft.dispose();
		editor.dispose();
	}
);

it('двойной щелчок и Enter передают только действующую область и её страницу для ввода', async () => {
	const { finish } = pngs();
	const props = interactive();
	const onedit = vi.fn();
	previewTemplate.mockResolvedValueOnce(response(page, page));
	const { rerender } = render(TemplatePreview, { ...props, onedit }, { wrapper: Tooltip.Provider });
	await vi.advanceTimersByTimeAsync(400);
	await finish(0);
	await finish(1);
	const button = screen.getAllByRole('button', { name: /Подпись слева/ })[1]!;
	await fireEvent.dblClick(button);
	expect(onedit).toHaveBeenCalledWith(page.regions[0], 1, 1);
	await fireEvent.keyDown(button, { key: 'Enter' });
	expect(onedit).toHaveBeenCalledTimes(2);
	await rerender({ revision: 2 });
	await fireEvent.dblClick(button);
	expect(onedit).toHaveBeenCalledTimes(2);
});

it.each(['overlap', 'outside', 'карта', 'PNG', 'сеть'] as const)(
	'проверка правки завершается и при отказе — %s',
	async (problem) => {
		const { finish } = pngs();
		const editor = editorOf(signed);
		const draft = createSheetDraft(editor);
		expect(await draft.begin([0])).toBe(true);
		const revision = draft.revision;
		const result = response(page);
		if (problem === 'сеть')
			previewTemplate.mockRejectedValueOnce(new ApiError(0, 'network', 'Сбой проверки', null));
		else {
			if (problem === 'overlap' || problem === 'outside')
				result.editor_pages = [{ ...page, issues: [{ code: problem, path: [0] }] }];
			if (problem === 'карта') delete result.editor_pages;
			previewTemplate.mockResolvedValueOnce(result);
		}
		previewTemplate.mockResolvedValueOnce(response(page));
		const view = render(
			TemplatePreview,
			{ ...interactive(), revision, draft, onvalidate: draft.validate },
			{ wrapper: Tooltip.Provider }
		);
		const confirmation = render(
			SheetConfirmation,
			{ draft, orderId: null, canEdit: true, info: null },
			{ wrapper: Tooltip.Provider }
		);
		const checking = () => screen.queryByText('Проверяю правку…');
		const save = screen.getByRole('button', { name: 'Сохранить' });
		try {
			expect(checking()).toBeVisible();
			expect(save).toBeDisabled();
			await vi.advanceTimersByTimeAsync(400);
			if (problem !== 'сеть') await finish(0, problem !== 'PNG');
			expect(save).toBeDisabled();
			expect(checking()).toBeNull();
			if (problem === 'overlap' || problem === 'outside') {
				expect(
					screen.getByText(
						problem === 'overlap' ? ru.templates.sheetOverlap : ru.templates.sheetOutside
					)
				).toBeVisible();
				draft.stage(signed);
				await view.rerender({ revision: draft.revision });
				draft.validate(revision, true);
				draft.validate(revision, false, new ApiError(403, 'forbidden', 'Старый отказ', null));
				expect(editor.canEdit).toBe(true);
			} else {
				if (problem === 'сеть')
					expect(screen.getAllByText('Сбой проверки').length).toBeGreaterThan(0);
				await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
				expect(screen.queryAllByText('Сбой проверки')).toHaveLength(0);
			}
			expect(checking()).toBeVisible();
			expect(save).toBeDisabled();
			await vi.advanceTimersByTimeAsync(400);
			await finish(problem === 'сеть' ? 0 : 1);
			expect(checking()).toBeNull();
			expect(save).toBeEnabled();
		} finally {
			confirmation.unmount();
			view.unmount();
			draft.dispose();
			editor.dispose();
		}
	}
);

describe('проверка последнего движения', () => {
	async function startMove(model = signed, first = page, hold?: Promise<boolean>) {
		const { finish } = pngs();
		const editor = editorOf(model);
		if (hold) vi.spyOn(editor, 'flush').mockImplementationOnce(() => hold);
		const draft = createSheetDraft(editor);
		const selected = first.regions[0]!;
		editor.select([0], { part: selected.part, row: selected.row });
		previewTemplate.mockResolvedValueOnce(response(first));
		const current = () => ({ revision: draft.revision, template: draft.template });
		const view = render(
			TemplatePreview,
			{ ...interactive(), ...current(), selected, draft, onvalidate: draft.validate },
			{ wrapper: Tooltip.Provider }
		);
		await vi.advanceTimersByTimeAsync(400);
		await finish(0);
		const button = screen.getByRole('button', { name: /Экземпляр сервиса/, pressed: true });
		button.focus();
		return {
			draft,
			press: async (key: string) => {
				await fireEvent.keyDown(button, { key });
				await vi.advanceTimersByTimeAsync(0);
			},
			load: async (number: number, doc: DocumentPages) => {
				previewTemplate.mockResolvedValueOnce(doc);
				await view.rerender(current());
				await vi.advanceTimersByTimeAsync(400);
				await finish(number);
			},
			dispose: () => {
				draft.dispose();
				editor.dispose();
			}
		};
	}
	it.each(['блок', 'строка'])('%s уже в начале, не открываем пустую правку', async (part) => {
		const table: Block = {
			copies: 'both',
			body: {
				type: 'fields',
				grid: false,
				rows: [{ label: 'Строка', value: 'Пример', bold: false, hide_if_empty: false }]
			}
		};
		const first = { ...page, regions: [{ ...page.regions[0]!, part: 'label' as const, row: 0 }] };
		const act =
			part === 'строка'
				? await startMove(templateOf('intake_act', [table]), first)
				: await startMove();
		await act.press('ArrowUp');
		expect(act.draft.active).toBe(false);
		expect(previewTemplate).toHaveBeenCalledTimes(1);
		act.dispose();
	});
	it('медленное автосохранение до движения не даёт прежней карте поглотить шаг', async () => {
		const pending = Promise.withResolvers<boolean>();
		const act = await startMove(signed, page, pending.promise);
		await act.press('ArrowDown');
		expect(act.draft.starting).toBe(true);
		await act.load(1, response(page));
		pending.resolve(true);
		await vi.advanceTimersByTimeAsync(0);
		expect(act.draft.template.blocks[0]?.print?.before_mm).toBe(0.5);
		act.dispose();
	});
	it('при повторе после отсутствующей карты по-прежнему можно отменить отвергнутый шаг', async () => {
		const act = await startMove();
		await act.press('ArrowDown');
		const miss = response(page);
		delete miss.editor_pages;
		await act.load(1, miss);
		expect(act.draft.active).toBe(true);
		expect(act.draft.canConfirm).toBe(false);
		await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		await act.load(2, response({ ...page, issues: [{ code: 'outside', path: [0] }] }));
		expect(act.draft.active).toBe(false);
		expect(act.draft.template).toEqual(signed);
		act.dispose();
	});
	it('старая ошибка другого блока не откатывает исправление первого, но мешает сохранению', async () => {
		const other = { code: 'overlap' as const, path: [1] };
		const model = templateOf('intake_act', [signature, signature]);
		const act = await startMove(model, {
			...page,
			issues: [{ code: 'overlap', path: [0] }, other]
		});
		await act.press('ArrowDown');
		await act.load(1, response({ ...page, issues: [other] }));
		expect(act.draft.active).toBe(true);
		expect(act.draft.template.blocks[0]?.print?.before_mm).toBe(0.5);
		expect(act.draft.canConfirm).toBe(false);
		expect(act.draft.placementError).toBeNull();
		act.dispose();
	});
});
