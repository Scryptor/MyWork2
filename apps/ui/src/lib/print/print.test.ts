import { supportReport } from '#lib/support/journal.js';
import { ru } from '#lib/i18n/ru.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { __resetHotkeysForTests } from '#lib/design/hotkeys.svelte.js';
import { layers } from '#lib/design/layers.svelte.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { DEFAULT_PRINT_SETTINGS, printSettings } from './settings.svelte.js';

// Printing a document: in the desktop program straight to the printer of its kind (acts, labels), in a
// browser or without a printer the preview. The program and the server are replaced here.
const platform = vi.hoisted(() => ({
	canPrintDirectly: vi.fn<() => boolean>(),
	listPrinters: vi.fn(),
	printFormat: vi.fn(),
	printerDpi: vi.fn(),
	printPdf: vi.fn(),
	printPages: vi.fn()
}));
vi.mock('#lib/print/platform.js', () => platform);
const documents = vi.hoisted(() => ({
	documentPdf: vi.fn(),
	documentPages: vi.fn(),
	documentBatchPdf: vi.fn()
}));
vi.mock('#lib/api/documents.js', () => documents);
const navigation = vi.hoisted(() => ({ goto: vi.fn(async () => {}) }));
vi.mock('$app/navigation', () => navigation);
vi.mock('$app/paths', () => ({ resolve: (p: string) => `/${p}` }));

import {
	ACT_DPI,
	actDpiHelp,
	documentOptions,
	documentTitle,
	forOrder,
	isLabel,
	issueKind,
	menuDocuments,
	openPreview,
	preview,
	previewPages,
	printDocument,
	printDocuments,
	batch,
	printBatch,
	stopBatch,
	printShortcut,
	printTarget,
	printerDpi,
	savePdf,
	savePdfBatch,
	showBatchResult,
	shortcutKind,
	targetKey
} from './print.svelte.js';

const PRINTERS = [
	{ name: 'Акты HP', is_default: true },
	{ name: 'Xprinter XP-365B', is_default: false }
];
const PAGES = { dpi: 300, width_mm: 58, height_mm: 40, pages: ['iVBORw0KGgo='] };

const rasterError = (field = 'dpi', code = 'too_many_pixels') =>
	new ApiError(422, 'validation', 'Проверьте введённые данные', {
		code: 'validation',
		message: 'Проверьте введённые данные',
		fields: [{ field, code, message: 'Страница слишком велика' }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});

const settle = async () => {
	for (let i = 0; i < 20; i++) await Promise.resolve();
};

beforeEach(() => {
	platform.canPrintDirectly.mockReturnValue(true);
	platform.listPrinters.mockResolvedValue(PRINTERS);
	platform.printFormat.mockResolvedValue('pdf');
	platform.printerDpi.mockResolvedValue(300);
	platform.printPdf.mockResolvedValue(undefined);
	platform.printPages.mockResolvedValue(undefined);
	documents.documentPdf.mockResolvedValue({
		blob: new Blob(['%PDF'], { type: 'application/pdf' }),
		filename: 'akt-priema-42.pdf'
	});
	documents.documentPages.mockResolvedValue(PAGES);
});

afterEach(() => {
	vi.clearAllMocks();
	printSettings.set(DEFAULT_PRINT_SETTINGS);
	localStorage.clear();
	preview.reset();
	toast.clear();
	__resetHotkeysForTests();
});

const toasts = () => toast.items.map((t) => [t.message, t.tone, t.action?.label]);

describe('the printer of a document', () => {
	const ACTS = [
		'intake_act',
		'issue_act',
		'warranty_intake_act',
		'warranty_issue_act',
		'blank_intake_act'
	] as const;
	const LABELS = ['sticker', 'calibration'] as const;

	beforeEach(() =>
		printSettings.set({
			actPrinter: 'Акты HP',
			labelPrinter: 'Xprinter XP-365B',
			actCopies: 2,
			labelCopies: 3,
			labelMm: [40, 30],
			offsetMm: [1.5, -1],
			dpi: 600
		})
	);

	it('для PDF и предпросмотра актов настройка наклеек не меняет сетку штрихкода', () => {
		expect(ACT_DPI).toBe(300);
		for (const dpi of [203, 600] as const) {
			printSettings.set({ dpi });
			for (const kind of ACTS) {
				expect(printTarget(kind)).toEqual({ printer: 'Акты HP', copies: 2, mediaMm: null });
				expect(documentOptions(kind)).toEqual({ printerDpi: 300 });
			}
		}
	});

	it('a sticker of a cell is printed once, whatever the copies of the order labels', () => {
		expect(printTarget('cell_sticker')).toMatchObject({ printer: 'Xprinter XP-365B', copies: 1 });
	});

	it('the sticker and the calibration go to the label printer in its size, offset and resolution', () => {
		for (const dpi of [203, 600] as const) {
			printSettings.set({ dpi });
			for (const kind of LABELS) {
				expect(printTarget(kind)).toEqual({
					printer: 'Xprinter XP-365B',
					copies: 3,
					mediaMm: [40, 30]
				});
				expect(documentOptions(kind)).toEqual({
					printerDpi: dpi,
					labelMm: [40, 30],
					offsetMm: [1.5, -1]
				});
			}
		}
	});

	it('печатает ровно выбранные экземпляры акта, не умножает их и не меняет наклейку', async () => {
		const target = { orderId: 7, intakeCopies: 1 } as const;
		await printDocuments(['intake_act', 'sticker'], target);
		expect(platform.printPdf.mock.calls.map(([job]) => job.copies)).toEqual([1, 3]);
		expect(documents.documentPdf.mock.calls[0]?.[1]).toEqual(target);
		expect(documents.documentPdf.mock.calls[1]?.[1]).toEqual({ orderId: 7 });
		platform.printFormat.mockResolvedValue('png');
		await printDocument('intake_act', { orderId: 7, intakeCopies: 2 });
		expect(platform.printPages).toHaveBeenLastCalledWith(expect.objectContaining({ copies: 1 }));
		await printDocument('intake_act', { orderId: 7 });
		expect(platform.printPages).toHaveBeenLastCalledWith(expect.objectContaining({ copies: 2 }));
	});

	it('сохраняет выбор в предпросмотре без принтера, отличает два задания', async () => {
		platform.listPrinters.mockResolvedValue([]);
		for (const intakeCopies of [1, 2] as const) {
			await printDocument('intake_act', { orderId: 19, intakeCopies });
		}
		expect(preview.current?.target.intakeCopies).toBe(1);
		preview.close();
		expect(preview.current?.target.intakeCopies).toBe(2);
	});

	it('использует разовое число копий в PDF и GDI и сохраняет настройку', async () => {
		await printDocument('issue_act', { orderId: 7 }, { copies: 4 });
		expect(platform.printPdf).toHaveBeenLastCalledWith(expect.objectContaining({ copies: 4 }));
		platform.printFormat.mockResolvedValue('png');
		await printDocument('issue_act', { orderId: 7 }, { copies: 3 });
		expect(platform.printPages).toHaveBeenLastCalledWith(expect.objectContaining({ copies: 3 }));
		await printDocument('issue_act', { orderId: 7 });
		expect(platform.printPages).toHaveBeenLastCalledWith(expect.objectContaining({ copies: 2 }));
	});

	it.each(['pdf', 'png'] as const)(
		'только акт получает заданную цветность (%s)',
		async (format) => {
			platform.printFormat.mockResolvedValue(format);
			const jobs = format === 'pdf' ? platform.printPdf : platform.printPages;
			printSettings.set({ actColor: 'color' });
			await printDocument('intake_act', { orderId: 42 });
			await printDocument('sticker', { orderId: 42 });
			printSettings.set({ actColor: 'driver' });
			await printDocument('issue_act', { orderId: 42 });
			expect(jobs).toHaveBeenCalledTimes(3);
			expect(jobs.mock.calls[0]![0]).toMatchObject({ printer: 'Акты HP', color: 'color' });
			expect(jobs.mock.calls[1]![0]).not.toHaveProperty('color');
			expect(jobs.mock.calls[2]![0]).not.toHaveProperty('color');
		}
	);

	it('prints a PDF on that printer and says where it went', async () => {
		await printDocument('sticker', { orderId: 42 });
		expect(documents.documentPdf).toHaveBeenCalledWith(
			'sticker',
			{ orderId: 42 },
			{ printerDpi: 600, labelMm: [40, 30], offsetMm: [1.5, -1] }
		);
		expect(platform.printPdf).toHaveBeenCalledWith({
			printer: 'Xprinter XP-365B',
			pdfBase64: btoa('%PDF'),
			copies: 3,
			mediaMm: [40, 30]
		});
		expect(toasts()).toEqual([['Отправлено на Xprinter XP-365B', 'success', undefined]]);
		expect(preview.current).toBeNull();
	});

	it('direct_print_warns_once', async () => {
		documents.documentPdf.mockResolvedValueOnce({
			blob: new Blob(['%PDF']),
			filename: 'akt-priema-42.pdf',
			splitActs: 1
		});
		await printDocument('intake_act', { orderId: 42 }, { pages: '1', copies: 3 });
		expect(documents.documentPdf).toHaveBeenCalledOnce();
		expect(platform.printPdf).toHaveBeenCalledExactlyOnceWith(
			expect.objectContaining({ copies: 3 })
		);
		expect(toast.items).toHaveLength(1);
		expect(toast.items[0]?.message).toMatch(
			/Отправлено на Акты HP.*Два экземпляра не поместились на одном листе/
		);
	});

	it('для Windows использует только результат успешного построения перед отправкой', async () => {
		platform.printFormat.mockResolvedValue('png');
		platform.printerDpi.mockResolvedValue(600);
		documents.documentPages
			.mockRejectedValueOnce(rasterError())
			.mockResolvedValueOnce({ ...PAGES, split_acts: 1 });
		await printDocument('intake_act', { orderId: 42, intakeCopies: 2 }, { pages: '1' });
		expect(documents.documentPages).toHaveBeenCalledTimes(2);
		expect(platform.printPages).toHaveBeenCalledExactlyOnceWith(
			expect.objectContaining({ dpi: 300, copies: 1 })
		);
		expect(toast.items).toHaveLength(1);
		expect(toast.items[0]?.message).toMatch(/Два экземпляра не поместились на одном листе/);
	});

	it('a PDF larger than one piece of the base64 encoder goes whole', async () => {
		// 0x8000 bytes a piece: three pieces and a bit, every byte value.
		const bytes = Uint8Array.from({ length: 3 * 0x8000 + 17 }, (_, i) => (i * 7 + 3) % 256);
		documents.documentPdf.mockResolvedValue({
			blob: new Blob([bytes], { type: 'application/pdf' }),
			filename: 'akt-priema-42.pdf'
		});
		await printDocument('intake_act', { orderId: 42 });
		const sent = platform.printPdf.mock.calls[0]![0].pdfBase64 as string;
		expect(Uint8Array.from(atob(sent), (c) => c.charCodeAt(0))).toEqual(bytes);
	});

	it('в Windows акт и его штрихкод строятся в разрешении выбранного принтера актов', async () => {
		printSettings.set({ dpi: 203 });
		platform.printFormat.mockResolvedValue('png');
		platform.printerDpi.mockResolvedValue(600);
		documents.documentPages.mockResolvedValue({
			...PAGES,
			dpi: 600,
			width_mm: 210,
			height_mm: 297
		});
		await printDocument('intake_act', { orderId: 42 });
		expect(platform.printerDpi).toHaveBeenCalledWith('Акты HP');
		expect(documents.documentPdf).not.toHaveBeenCalled();
		expect(documents.documentPages).toHaveBeenCalledWith(
			'intake_act',
			{ orderId: 42 },
			{ printerDpi: 600, dpi: 600 }
		);
		expect(platform.printPages).toHaveBeenCalledWith({
			printer: 'Акты HP',
			pagesBase64: PAGES.pages,
			dpi: 600,
			widthMm: 210,
			heightMm: 297,
			label: false,
			copies: 2
		});
		expect(toasts()).toEqual([['Отправлено на Акты HP', 'success', undefined]]);
	});

	it('акт A3 сверх лимита в 600 dpi перестраивается в 300 dpi и уходит на принтер один раз', async () => {
		platform.printFormat.mockResolvedValue('png');
		platform.printerDpi.mockResolvedValue(600);
		documents.documentPages
			.mockRejectedValueOnce(rasterError())
			.mockResolvedValue({ ...PAGES, width_mm: 297, height_mm: 420 });
		await printDocument('issue_act', { orderId: 42 }, { pages: '2', copies: 4 });
		expect(documents.documentPages.mock.calls).toEqual([
			['issue_act', { orderId: 42 }, { printerDpi: 600, dpi: 600, pages: '2' }],
			['issue_act', { orderId: 42 }, { printerDpi: 300, dpi: 300, pages: '2' }]
		]);
		expect(platform.printPages).toHaveBeenCalledOnce();
		expect(platform.printPages).toHaveBeenCalledWith(
			expect.objectContaining({ dpi: 300, widthMm: 297, heightMm: 420, copies: 4 })
		);
		expect(toasts()).toEqual([['Отправлено на Акты HP', 'success', undefined]]);
	});

	it.each([
		['sticker', 600, rasterError()],
		['issue_act', 300, rasterError()],
		['issue_act', 203, rasterError()],
		['issue_act', 600, rasterError('logo')],
		['issue_act', 600, rasterError('dpi', 'out_of_range')]
	] as const)(
		'нет повторного запроса для %s с разрешением %i и отказом %j',
		async (kind, dpi, error) => {
			platform.printFormat.mockResolvedValue('png');
			platform.printerDpi.mockResolvedValue(dpi);
			documents.documentPages.mockRejectedValue(error);
			await printDocument(kind, { orderId: 42 });
			expect(documents.documentPages).toHaveBeenCalledOnce();
			expect(platform.printPages).not.toHaveBeenCalled();
			expect(toast.items[0]?.tone).toBe('danger');
		}
	);

	it('повторный отказ при построении акта останавливает печать', async () => {
		platform.printFormat.mockResolvedValue('png');
		platform.printerDpi.mockResolvedValue(600);
		documents.documentPages.mockRejectedValue(rasterError());
		await printDocument('issue_act', { orderId: 42 });
		expect(documents.documentPages).toHaveBeenCalledTimes(2);
		expect(platform.printPages).not.toHaveBeenCalled();
		expect(toast.items[0]?.tone).toBe('danger');
	});

	it('после отправки принтеру ни растр, ни задание не повторяются', async () => {
		platform.printFormat.mockResolvedValue('png');
		platform.printerDpi.mockResolvedValue(600);
		platform.printPages.mockRejectedValue(rasterError());
		await printDocument('issue_act', { orderId: 42 });
		expect(documents.documentPages).toHaveBeenCalledOnce();
		expect(platform.printPages).toHaveBeenCalledOnce();
		expect(toast.items[0]?.tone).toBe('danger');
	});

	it('старый мост без запроса DPI сохраняет печать актов в 300 dpi', async () => {
		platform.printFormat.mockResolvedValue('png');
		platform.printerDpi.mockRejectedValue(new Error('Команда недоступна'));
		await printDocument('issue_act', { orderId: 42 });
		expect(documents.documentPages).toHaveBeenCalledWith(
			'issue_act',
			{ orderId: 42 },
			{ printerDpi: 300, dpi: 300 }
		);
		expect(platform.printPages).toHaveBeenCalledOnce();
	});

	it('Windows: a label in pages of PNG at the label printer’s resolution', async () => {
		platform.printFormat.mockResolvedValue('png');
		documents.documentPages.mockResolvedValue({ ...PAGES, dpi: 600 });
		await printDocument('sticker', { orderId: 42 });
		expect(platform.printerDpi).not.toHaveBeenCalled();
		expect(documents.documentPages).toHaveBeenCalledWith(
			'sticker',
			{ orderId: 42 },
			{ printerDpi: 600, labelMm: [40, 30], offsetMm: [1.5, -1], dpi: 600 }
		);
		expect(platform.printPages).toHaveBeenCalledWith(
			expect.objectContaining({ printer: 'Xprinter XP-365B', dpi: 600, copies: 3, label: true })
		);
	});

	it('only the pages chosen in the preview: the PDF and the pages of Windows', async () => {
		await printDocument('intake_act', { orderId: 42 }, { noPreview: true, pages: '1' });
		expect(documents.documentPdf).toHaveBeenCalledWith(
			'intake_act',
			{ orderId: 42 },
			{ printerDpi: 300, pages: '1' }
		);
		platform.printFormat.mockResolvedValue('png');
		await printDocument('intake_act', { orderId: 42 }, { noPreview: true, pages: '2-3' });
		expect(documents.documentPages).toHaveBeenCalledWith(
			'intake_act',
			{ orderId: 42 },
			{ printerDpi: 300, dpi: 300, pages: '2-3' }
		);
	});

	it('«Принтер по умолчанию» is the system’s default printer, named in the notice', async () => {
		printSettings.set({ actPrinter: null });
		await printDocument('issue_act', { orderId: 5 });
		expect(platform.printPdf).toHaveBeenCalledWith(
			expect.objectContaining({ printer: 'Акты HP', mediaMm: null, copies: 2 })
		);
		expect(toasts()).toEqual([['Отправлено на Акты HP', 'success', undefined]]);
	});
});

describe('without a printer: the preview', () => {
	it('in a browser the preview opens, nothing is asked of the program or the server', async () => {
		platform.canPrintDirectly.mockReturnValue(false);
		await printDocument('intake_act', { orderId: 42 });
		expect(preview.current).toEqual({
			kind: 'intake_act',
			target: { orderId: 42 },
			kinds: ['intake_act']
		});
		expect(platform.listPrinters).not.toHaveBeenCalled();
		expect(documents.documentPdf).not.toHaveBeenCalled();
		expect(toast.items).toEqual([]);
	});

	it('a computer without printers opens the preview instead of an error', async () => {
		platform.listPrinters.mockResolvedValue([]);
		printSettings.set({ actPrinter: 'Акты HP' });
		await printDocument('issue_act', { orderId: 7 });
		expect(preview.current?.kind).toBe('issue_act');
		expect(platform.printPdf).not.toHaveBeenCalled();
		expect(toast.items).toEqual([]);
	});

	it('no default printer in the system: the preview too', async () => {
		platform.listPrinters.mockResolvedValue([{ name: 'Акты HP', is_default: false }]);
		await printDocument('sticker', { orderId: 7 });
		expect(preview.current?.kind).toBe('sticker');
		expect(platform.printPdf).not.toHaveBeenCalled();
	});

	it('asked from the preview with no printer in the system: «Принтеры не найдены»', async () => {
		platform.listPrinters.mockResolvedValue([]);
		printSettings.set({ actPrinter: 'Акты HP' });
		await printDocument('intake_act', { orderId: 7 }, { noPreview: true });
		expect(preview.current).toBeNull();
		expect(supportReport().text).toContain('Принтеры не найдены');
		expect(toasts()).toEqual([['Принтеры не найдены', 'danger', 'Настройки печати']]);
	});

	it('asked from the preview (no preview): a notice with «Настройки печати», the preview does not come back', async () => {
		platform.listPrinters.mockResolvedValue([{ name: 'Акты HP', is_default: false }]);
		await printDocument('intake_act', { orderId: 7 }, { noPreview: true });
		expect(preview.current).toBeNull();
		expect(platform.printPdf).not.toHaveBeenCalled();
		expect(toasts()).toEqual([
			['Принтер не выбран, а принтера по умолчанию в системе нет', 'danger', 'Настройки печати']
		]);
		await toast.items[0]!.action!.run();
		expect(navigation.goto).toHaveBeenCalledWith('/settings/print');
		expect(preview.current).toBeNull();
	});
});

describe('a failure', () => {
	it('of the printer is told with its text, and «Предпросмотр» opens the document', async () => {
		printSettings.set({ actPrinter: 'Акты HP' });
		platform.printPdf.mockRejectedValue(new Error('Принтер «Акты HP» не найден'));
		await printDocument('intake_act', { orderId: 42 });
		expect(toasts()).toEqual([
			['Не удалось напечатать. Принтер «Акты HP» не найден', 'danger', 'Предпросмотр']
		]);
		expect(preview.current).toBeNull();
		await toast.items[0]!.action!.run();
		expect(preview.current).toEqual({
			kind: 'intake_act',
			target: { orderId: 42 },
			kinds: ['intake_act']
		});
	});

	it('of the server is told with its message', async () => {
		documents.documentPdf.mockRejectedValue(
			new ApiError(404, 'not_found', 'Заказ не найден', null)
		);
		await printDocument('issue_act', { orderId: 1 });
		expect(toasts()).toEqual([
			['Не удалось напечатать. Заказ не найден', 'danger', 'Предпросмотр']
		]);
	});

	it('never throws: what called it (an intake, an issue) is done already', async () => {
		platform.listPrinters.mockRejectedValue('lpstat: ошибка');
		await expect(printDocument('intake_act', { orderId: 1 })).resolves.toBeUndefined();
		expect(toasts()).toEqual([['Не удалось напечатать', 'danger', 'Предпросмотр']]);
	});
});

describe('смена сеанса во время печати', () => {
	const target = { orderId: 42 };
	const file = { filename: 'akt.pdf', blob: new Blob(['%PDF']), splitActs: 1 };

	it.each(['акт', 'пачка'])(
		'запоздавший PDF не скачивается и не показывает перенос · %s',
		async (kind) => {
			const response = Promise.withResolvers<typeof file>();
			const batch = kind === 'пачка';
			const request = batch ? documents.documentBatchPdf : documents.documentPdf;
			request.mockReturnValueOnce(response.promise);
			URL.createObjectURL = () => 'blob:pdf';
			URL.revokeObjectURL = () => {};
			const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
			try {
				const saving = batch ? savePdfBatch('intake_act', [42, 43]) : savePdf('intake_act', target);
				expect(request).toHaveBeenCalledOnce();
				resetSession();
				response.resolve(file);
				await saving;
				expect(click).not.toHaveBeenCalled();
				expect(toasts()).toEqual([]);
			} finally {
				click.mockRestore();
			}
		}
	);

	it('отказ при скачивании пачки виден только в исходном сеансе', async () => {
		const pending = Promise.withResolvers<never>();
		const error = new ApiError(404, 'not_found', 'Заказ не найден', null);
		documents.documentBatchPdf.mockReturnValueOnce(pending.promise).mockRejectedValueOnce(error);
		const saving = savePdfBatch('intake_act', [42, 43]);
		expect(documents.documentBatchPdf).toHaveBeenCalledOnce();
		resetSession();
		pending.reject(error);
		await expect(saving).resolves.toBeUndefined();
		expect(toasts()).toEqual([]);
		await expect(savePdfBatch('intake_act', [42, 43])).rejects.toBe(error);
	});

	it('до события storage уже не отдаёт акт другому сотруднику', async () => {
		setToken('сессия-1', true, 1);
		try {
			const response = Promise.withResolvers<typeof file>();
			documents.documentPdf.mockReturnValueOnce(response.promise);
			const printing = printDocument('intake_act', target);
			await settle();
			expect(documents.documentPdf).toHaveBeenCalledOnce();
			localStorage.setItem('mw.session', JSON.stringify({ token: 'сессия-2', user_id: 2 }));
			response.resolve(file);
			await printing;
			expect(platform.printPdf).not.toHaveBeenCalled();
			expect(toasts()).toEqual([]);
		} finally {
			clearToken();
		}
	});

	it.each(['есть', 'нет', 'отказ'])(
		'после ожидания списка принтеров ничего не открывает · %s',
		async (state) => {
			const printers = Promise.withResolvers<typeof PRINTERS>();
			platform.listPrinters.mockReturnValueOnce(printers.promise);
			const printing = printDocument('intake_act', target);
			resetSession();
			if (state === 'отказ') printers.reject(new Error('Нет доступа'));
			else printers.resolve(state === 'есть' ? PRINTERS : []);
			await printing;
			expect(platform.printFormat).not.toHaveBeenCalled();
			expect(documents.documentPdf).not.toHaveBeenCalled();
			expect(preview.current).toBeNull();
			expect(toasts()).toEqual([]);
		}
	);

	it('после ожидания формата не запрашивает акт или следующую наклейку', async () => {
		const format = Promise.withResolvers<string>();
		platform.printFormat.mockReturnValueOnce(format.promise);
		const printing = printDocuments(['intake_act', 'sticker'], target);
		await settle();
		expect(platform.printFormat).toHaveBeenCalledOnce();
		resetSession();
		format.resolve('pdf');
		await printing;
		expect(platform.listPrinters).toHaveBeenCalledOnce();
		expect(documents.documentPdf).not.toHaveBeenCalled();
		expect(toasts()).toEqual([]);
	});

	it('401 прекращает печать комплекта без отправки наклейки и старой ошибки', async () => {
		documents.documentPdf.mockRejectedValueOnce(
			new ApiError(401, 'unauthenticated', 'Сеанс завершён', null)
		);
		await printDocuments(['intake_act', 'sticker'], target);
		expect(documents.documentPdf).toHaveBeenCalledOnce();
		expect(platform.printPdf).not.toHaveBeenCalled();
		expect(toasts()).toEqual([]);
	});

	it('завершение преобразования PDF в base64 после выхода не отправляет файл', async () => {
		const bytes = Promise.withResolvers<ArrayBuffer>();
		const blob = { arrayBuffer: vi.fn(() => bytes.promise) };
		documents.documentPdf.mockResolvedValueOnce({ ...file, blob });
		const printing = printDocument('issue_act', target);
		await settle();
		expect(blob.arrayBuffer).toHaveBeenCalledOnce();
		resetSession();
		bytes.resolve(new ArrayBuffer(4));
		await printing;
		expect(platform.printPdf).not.toHaveBeenCalled();
		expect(toasts()).toEqual([]);
	});

	it.each(['успех', 'лимит'])(
		'не отправляет растр и не повторяет построение после выхода · %s',
		async (state) => {
			platform.printFormat.mockResolvedValue('png');
			platform.printerDpi.mockResolvedValue(600);
			const pages = Promise.withResolvers<typeof PAGES>();
			documents.documentPages.mockReturnValueOnce(pages.promise);
			const printing = printDocument('issue_act', target);
			await settle();
			expect(documents.documentPages).toHaveBeenCalledOnce();
			resetSession();
			if (state === 'лимит') pages.reject(rasterError());
			else pages.resolve(PAGES);
			await printing;
			expect(documents.documentPages).toHaveBeenCalledOnce();
			expect(platform.printPages).not.toHaveBeenCalled();
			expect(toasts()).toEqual([]);
		}
	);

	it.each(['успех', 'отказ'])(
		'не повторяет отправленное задание и не сообщает старый результат · %s',
		async (state) => {
			const sent = Promise.withResolvers<void>();
			documents.documentPdf.mockResolvedValueOnce(file);
			platform.printPdf.mockReturnValueOnce(sent.promise);
			const printing = printDocuments(['intake_act', 'sticker'], target);
			await vi.waitFor(() => expect(platform.printPdf).toHaveBeenCalledOnce());
			resetSession();
			if (state === 'отказ') sent.reject(new Error('Нет бумаги'));
			else sent.resolve();
			await printing;
			expect(platform.printPdf).toHaveBeenCalledOnce();
			expect(documents.documentPdf).toHaveBeenCalledOnce();
			expect(toasts()).toEqual([]);
			expect(preview.current).toBeNull();
		}
	);

	it('действия из прежних уведомлений не открывают заказ или настройки', async () => {
		platform.printPdf.mockRejectedValueOnce(new Error('Нет бумаги'));
		await printDocument('issue_act', target);
		platform.listPrinters.mockResolvedValueOnce([]);
		await printDocument('intake_act', target, { noPreview: true });
		const actions = toast.items.map((item) => item.action!);
		expect(actions.map((a) => a.label)).toEqual(['Предпросмотр', 'Настройки печати']);
		resetSession();
		for (const action of actions) await action.run();
		expect(preview.current).toBeNull();
		expect(navigation.goto).not.toHaveBeenCalled();
	});

	it('новое задание того же заказа проходит и остаётся единственным после старого ответа', async () => {
		const old = Promise.withResolvers<typeof file>();
		const next = Promise.withResolvers<typeof file>();
		documents.documentPdf.mockReturnValueOnce(old.promise).mockReturnValueOnce(next.promise);
		const first = printDocument('issue_act', target);
		await settle();
		resetSession();
		const second = printDocument('issue_act', target);
		await settle();
		const requested = documents.documentPdf.mock.calls.length;
		old.resolve(file);
		await first;
		const duplicate = printDocument('issue_act', target);
		await settle();
		next.resolve({ ...file, splitActs: 0 });
		await Promise.all([second, duplicate]);
		expect(requested).toBe(2);
		expect(documents.documentPdf).toHaveBeenCalledTimes(2);
		expect(platform.printPdf).toHaveBeenCalledOnce();
		expect(toasts()).toEqual([['Отправлено на Акты HP', 'success', undefined]]);
	});
});

describe('one job at a time', () => {
	/** `printPdf` that answers every job sent to it when told to. */
	function slowPrinter() {
		const answers: (() => void)[] = [];
		platform.printPdf.mockImplementation(() => new Promise<void>((r) => answers.push(r)));
		return () => answers.forEach((answer) => answer());
	}

	it('a second press while the document is on its way to the printer sends nothing more', async () => {
		const done = slowPrinter();
		const first = printDocument('intake_act', { orderId: 42 });
		await vi.waitFor(() => expect(platform.printPdf).toHaveBeenCalledOnce());
		const second = printDocument('intake_act', { orderId: 42 });
		await settle();
		done();
		await Promise.all([first, second]);
		expect(platform.printPdf).toHaveBeenCalledOnce();
		expect(documents.documentPdf).toHaveBeenCalledOnce();
		expect(toasts()).toEqual([['Отправлено на Акты HP', 'success', undefined]]);
	});

	it('once it has gone the next press prints again; another document prints meanwhile', async () => {
		const done = slowPrinter();
		const act = printDocument('intake_act', { orderId: 42 });
		await vi.waitFor(() => expect(platform.printPdf).toHaveBeenCalledOnce());
		const sticker = printDocument('sticker', { orderId: 42 });
		const otherOrder = printDocument('intake_act', { orderId: 43 });
		await vi.waitFor(() => expect(platform.printPdf).toHaveBeenCalledTimes(3));
		done();
		await Promise.all([act, sticker, otherOrder]);
		platform.printPdf.mockResolvedValue(undefined);
		await printDocument('intake_act', { orderId: 42 });
		expect(platform.printPdf).toHaveBeenCalledTimes(4);
	});

	it('the same document with other pages chosen is another job: both go to the printer', async () => {
		const done = slowPrinter();
		const first = printDocument('intake_act', { orderId: 42 }, { noPreview: true, pages: '1' });
		await vi.waitFor(() => expect(platform.printPdf).toHaveBeenCalledOnce());
		const second = printDocument('intake_act', { orderId: 42 }, { noPreview: true, pages: '2' });
		const whole = printDocument('intake_act', { orderId: 42 }, { noPreview: true });
		await vi.waitFor(() => expect(platform.printPdf).toHaveBeenCalledTimes(3));
		// The same pages again while they are on their way: dropped.
		const again = printDocument('intake_act', { orderId: 42 }, { noPreview: true, pages: '2' });
		await settle();
		done();
		await Promise.all([first, second, whole, again]);
		expect(platform.printPdf).toHaveBeenCalledTimes(3);
		expect(documents.documentPdf.mock.calls.map((c) => c[2])).toEqual([
			{ printerDpi: 300, pages: '1' },
			{ printerDpi: 300, pages: '2' },
			{ printerDpi: 300 }
		]);
	});

	it('a failed job does not hold the document back', async () => {
		platform.printPdf.mockRejectedValueOnce(new Error('Принтер «Акты HP» не найден'));
		await printDocument('intake_act', { orderId: 42 });
		await printDocument('intake_act', { orderId: 42 });
		expect(platform.printPdf).toHaveBeenCalledTimes(2);
	});
});

describe('several documents', () => {
	it('print one after another; in a browser their previews follow one another', async () => {
		platform.canPrintDirectly.mockReturnValue(false);
		await printDocuments(['intake_act', 'sticker'], { orderId: 9 });
		expect(preview.current?.kind).toBe('intake_act');
		preview.close();
		expect(preview.current?.kind).toBe('sticker');
		preview.close();
		expect(preview.current).toBeNull();
	});

	it('over a form that stays open: without a printer a notice, never a preview over it', async () => {
		platform.listPrinters.mockResolvedValue([{ name: 'Акты HP', is_default: false }]);
		await printDocuments(['intake_act', 'sticker'], { orderId: 9 }, { noPreview: true });
		expect(preview.current).toBeNull();
		expect(platform.printPdf).not.toHaveBeenCalled();
		expect(toasts()).toEqual([
			['Принтер не выбран, а принтера по умолчанию в системе нет', 'danger', 'Настройки печати']
		]);
	});

	it('over a form that stays open: a computer without printers is one notice «Принтеры не найдены», not two', async () => {
		platform.listPrinters.mockResolvedValue([]);
		await printDocuments(['intake_act', 'sticker'], { orderId: 9 }, { noPreview: true });
		expect(preview.current).toBeNull();
		expect(toasts()).toEqual([['Принтеры не найдены', 'danger', 'Настройки печати']]);
	});

	it('over a form that stays open: different reasons for the act and the sticker are told once each', async () => {
		platform.listPrinters.mockResolvedValue([{ name: 'Акты HP', is_default: false }]);
		printSettings.set({ actPrinter: 'Акты HP' });
		await printDocuments(['intake_act', 'sticker'], { orderId: 9 }, { noPreview: true });
		expect(platform.printPdf).toHaveBeenCalledOnce();
		expect(toasts()).toEqual([
			['Отправлено на Акты HP', 'success', undefined],
			['Принтер не выбран, а принтера по умолчанию в системе нет', 'danger', 'Настройки печати']
		]);
	});

	it('over a form that stays open: with a printer each goes to it', async () => {
		await printDocuments(['intake_act', 'sticker'], { orderId: 9 }, { noPreview: true });
		expect(platform.printPdf.mock.calls.map(([a]) => a.printer)).toEqual(['Акты HP', 'Акты HP']);
		expect(preview.current).toBeNull();
	});

	it('the same document asked again while its preview is open is not queued twice', () => {
		openPreview('intake_act', { orderId: 9 });
		openPreview('intake_act', { orderId: 9 });
		preview.close();
		expect(preview.current).toBeNull();
	});
});

describe('«Сохранить PDF»', () => {
	it('saves the PDF under the name the server gave it', async () => {
		const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
		URL.createObjectURL = () => 'blob:pdf';
		URL.revokeObjectURL = () => {};
		const names: string[] = [];
		click.mockImplementation(function (this: HTMLAnchorElement) {
			names.push(this.download);
		});
		await savePdf('intake_act', { orderId: 42 });
		expect(documents.documentPdf).toHaveBeenCalledWith(
			'intake_act',
			{ orderId: 42 },
			{ printerDpi: 300 }
		);
		expect(names).toEqual(['akt-priema-42.pdf']);
		click.mockRestore();
	});

	it('один раз скачивает выбранную страницу и сообщает о переносе исходной пары', async () => {
		documents.documentPdf.mockResolvedValueOnce({
			blob: new Blob(['%PDF']),
			filename: 'akt-priema-42.pdf',
			splitActs: 1
		});
		URL.createObjectURL = () => 'blob:pdf';
		URL.revokeObjectURL = () => {};
		const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
		try {
			await savePdf('intake_act', { orderId: 42 }, '1');
			expect(documents.documentPdf).toHaveBeenCalledOnce();
			expect(click).toHaveBeenCalledOnce();
			expect(toast.items).toHaveLength(1);
			expect(toast.items[0]?.message).toMatch(/Два экземпляра не поместились на одном листе/);
		} finally {
			click.mockRestore();
		}
	});

	it('of the pages chosen in the preview', async () => {
		const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
		URL.createObjectURL = () => 'blob:pdf';
		URL.revokeObjectURL = () => {};
		await savePdf('intake_act', { orderId: 42 }, '1');
		expect(documents.documentPdf).toHaveBeenCalledWith(
			'intake_act',
			{ orderId: 42 },
			{ printerDpi: 300, pages: '1' }
		);
		click.mockRestore();
	});
});

describe('the menu «Печать»', () => {
	it('has the acts and the sticker; the warranty acts only for an order that was issued', () => {
		expect(menuDocuments(true, true)).toEqual(['intake_act', 'sticker', 'warranty_intake_act']);
		expect(menuDocuments(false)).toEqual(['intake_act', 'issue_act', 'sticker']);
		expect(menuDocuments(true)).toEqual([
			'intake_act',
			'issue_act',
			'sticker',
			'warranty_intake_act',
			'warranty_issue_act'
		]);
	});
});

describe('Ctrl/⌘P', () => {
	const press = (repeat = false) => {
		const e = new KeyboardEvent('keydown', {
			key: 'p',
			code: 'KeyP',
			ctrlKey: true,
			repeat,
			bubbles: true,
			cancelable: true
		});
		document.body.dispatchEvent(e);
		return e;
	};

	it('prints the act of the order’s state: the intake act until it is issued, then the issue act', () => {
		expect(shortcutKind(false)).toBe('intake_act');
		expect(shortcutKind(true)).toBe('issue_act');
	});

	it('runs in fields too and takes the key: the browser prints no page', () => {
		const run = vi.fn();
		printShortcut(run);
		const input = document.createElement('input');
		document.body.append(input);
		input.focus();
		const e = new KeyboardEvent('keydown', {
			key: 'p',
			code: 'KeyP',
			ctrlKey: true,
			bubbles: true,
			cancelable: true
		});
		input.dispatchEvent(e);
		expect(run).toHaveBeenCalledOnce();
		expect(e.defaultPrevented).toBe(true);
		input.remove();
	});

	it('over a dialog or a menu does nothing, and the browser still prints no page', () => {
		const run = vi.fn();
		printShortcut(run);
		const close = layers.open('modal', () => {});
		expect(press().defaultPrevented).toBe(true);
		expect(run).not.toHaveBeenCalled();
		close();
		press();
		expect(run).toHaveBeenCalledOnce();
	});

	it('a held key prints once: its repeats are taken, nothing more is printed', () => {
		const run = vi.fn();
		printShortcut(run);
		press();
		const repeats = [press(true), press(true), press(true)];
		expect(run).toHaveBeenCalledOnce();
		expect(repeats.map((e) => e.defaultPrevented)).toEqual([true, true, true]);
	});

	it('while `when` says no, the key goes to an older registration (the card under the panel)', async () => {
		const card = vi.fn();
		const panel = vi.fn();
		let panelOpen = true;
		printShortcut(card, () => !panelOpen);
		printShortcut(panel, () => panelOpen);
		press();
		panelOpen = false;
		press();
		await settle();
		expect([panel.mock.calls.length, card.mock.calls.length]).toEqual([1, 1]);
	});
});

describe('Вид акта при выдаче', () => {
	it('использует признак статуса до выдачи', () => {
		expect(issueKind(true)).toBe('warranty_issue_act');
		expect(issueKind(false)).toBe('issue_act');
		expect(issueKind(undefined)).toBe('issue_act');
	});
});

describe('the sentence about acts under the printer resolution', () => {
	it('в Windows указан предел разрешения принтера, у PDF сетка штрихкода', () => {
		expect(actDpiHelp('png')).toBe(
			'Акты печатаются с разрешением принтера до 600 точек на дюйм. Эта настройка на них не влияет.'
		);
		for (const format of ['pdf', null] as const)
			expect(actDpiHelp(format)).toBe(
				'Акты уходят на принтер в PDF; штрихкод выровнен по сетке 300 точек на дюйм. Эта настройка на них не влияет.'
			);
	});
});

describe('the sentence about acts while the format of the program is not known', () => {
	it('in the program, without an answer: no word about a PDF', () => {
		expect(actDpiHelp(null, true)).toBe(ru.help.print.dpiActsNeutral);
		expect(actDpiHelp(null, true)).not.toContain('PDF');
		// The answer wins; a browser prints through a PDF.
		expect(actDpiHelp('png', true)).toBe(ru.help.print.dpiActsPng);
		expect(actDpiHelp('pdf', true)).toBe(ru.help.print.dpiActsPdf);
		expect(actDpiHelp(null, false)).toBe(ru.help.print.dpiActsPdf);
	});
});

describe('printing a batch of orders', () => {
	const ORDERS = [
		{ id: 11, number: '№ 11' },
		{ id: 12, number: '№ 12' },
		{ id: 13, number: '№ 13' }
	];
	const sentIds = () => documents.documentPdf.mock.calls.map((c) => c[1].orderId);

	function silentStop(result: Awaited<ReturnType<typeof printBatch>>) {
		expect(result).toEqual({ sent: 0, splitActs: 0, failed: [], stopped: true, printer: null });
		showBatchResult(result);
		expect(toasts()).toEqual([]);
	}

	it('сохраняет одну цветность для всей пачки с начала выбора очереди', async () => {
		printSettings.set({ actColor: 'monochrome' });
		const running = printBatch('intake_act', ORDERS);
		printSettings.set({ actColor: 'color' });
		expect((await running).sent).toBe(3);
		expect(platform.printPdf.mock.calls.map(([job]) => job.color)).toEqual([
			'monochrome',
			'monochrome',
			'monochrome'
		]);
	});

	it('пачка не переживает сеанс', async () => {
		const first = Promise.withResolvers<void>();
		platform.printPdf.mockReturnValueOnce(first.promise);
		const running = printBatch('intake_act', ORDERS);
		await vi.waitFor(() => expect(platform.printPdf).toHaveBeenCalledOnce());
		resetSession();
		first.resolve();
		const result = await running;
		expect(sentIds()).toEqual([11]);
		silentStop(result);
	});

	it('смена сеанса освобождает пачку, а прежний ответ не сбрасывает новую', async () => {
		const previous = Promise.withResolvers<void>();
		const current = Promise.withResolvers<void>();
		platform.printPdf.mockReturnValueOnce(previous.promise).mockReturnValueOnce(current.promise);
		const first = printBatch('intake_act', ORDERS);
		await vi.waitFor(() => expect(platform.printPdf).toHaveBeenCalledOnce());
		resetSession();
		const idle = batch.progress;
		const second = printBatch('intake_act', ORDERS.slice(0, 1));
		await settle();
		previous.resolve();
		silentStop(await first);
		const progress = batch.progress;
		current.resolve();
		const finished = await second;
		expect(idle).toBeNull();
		expect(progress).toEqual({ done: 0, total: 1 });
		expect(finished.sent).toBe(1);
		expect(sentIds()).toEqual([11, 11]);
		expect(batch.progress).toBeNull();
	});

	it('401 завершает пачку', async () => {
		documents.documentPdf
			.mockResolvedValueOnce({ blob: new Blob(['%PDF']) })
			.mockRejectedValueOnce(new ApiError(401, 'unauthenticated', 'Сеанс завершён', null));
		const result = await printBatch('intake_act', ORDERS);
		expect(sentIds()).toEqual([11, 12]);
		silentStop(result);
	});

	it('после выхода не сообщает об отсутствии принтера', async () => {
		const printers = Promise.withResolvers<never[]>();
		platform.listPrinters.mockReturnValueOnce(printers.promise);
		const running = printBatch('intake_act', ORDERS);
		resetSession();
		printers.resolve([]);
		silentStop(await running);
	});

	it('не запрашивает документ от имени другого сотрудника после ожидания формата принтера', async () => {
		const format = Promise.withResolvers<string>();
		platform.printFormat.mockReturnValueOnce(format.promise);
		const running = printBatch('intake_act', ORDERS);
		await settle();
		expect(platform.printFormat).toHaveBeenCalledOnce();
		resetSession();
		format.resolve('pdf');
		const result = await running;
		expect(sentIds()).toEqual([]);
		silentStop(result);
	});

	it('printBatch sends each order once, in order', async () => {
		const progress: [number, number][] = [];
		const r = await printBatch('sticker', ORDERS, { onprogress: (d, t) => progress.push([d, t]) });
		expect(sentIds()).toEqual([11, 12, 13]);
		expect(platform.printPdf).toHaveBeenCalledTimes(3);
		expect(r).toEqual({ sent: 3, splitActs: 0, failed: [], stopped: false, printer: 'Акты HP' });
		expect(progress).toEqual([
			[1, 3],
			[2, 3],
			[3, 3]
		]);
	});

	it('printBatch goes on after a failure', async () => {
		platform.printPdf
			.mockResolvedValueOnce(undefined)
			.mockRejectedValueOnce(new Error('Бумага закончилась'))
			.mockResolvedValueOnce(undefined);
		const r = await printBatch('intake_act', ORDERS, {});
		expect(r.sent).toBe(2);
		expect(r.failed).toEqual([{ number: '№ 12', text: 'Бумага закончилась' }]);
		expect(r.stopped).toBe(false);
		expect(sentIds()).toEqual([11, 12, 13]);
	});

	it('printBatch stops after the current order', async () => {
		const stop = new AbortController();
		const r = await printBatch('intake_act', ORDERS, {
			signal: stop.signal,
			onprogress: () => stop.abort()
		});
		expect(r).toEqual({ sent: 1, splitActs: 0, failed: [], stopped: true, printer: 'Акты HP' });
		expect(sentIds()).toEqual([11]);
	});

	it('printBatch without a printer tells it once', async () => {
		platform.listPrinters.mockResolvedValue([]);
		const r = await printBatch('intake_act', ORDERS, {});
		expect(documents.documentPdf).not.toHaveBeenCalled();
		expect(platform.printPdf).not.toHaveBeenCalled();
		expect(r).toEqual({ sent: 0, splitActs: 0, failed: [], stopped: false, printer: null });
		expect(toasts()).toEqual([['Принтеры не найдены', 'danger', 'Настройки печати']]);
	});

	it('a second printBatch while one runs is dropped', async () => {
		const first = printBatch('intake_act', ORDERS, {});
		const second = await printBatch('intake_act', ORDERS, {});
		expect(second).toEqual({ sent: 0, splitActs: 0, failed: [], stopped: false, printer: null });
		expect((await first).sent).toBe(3);
		expect(sentIds()).toEqual([11, 12, 13]);
		// Once it is over the next one runs.
		expect((await printBatch('intake_act', ORDERS, {})).sent).toBe(3);
	});

	it('the running batch is in module state: its progress shows, stopBatch stops after the current order', async () => {
		expect(batch.progress).toBeNull();
		const seen: ({ done: number; total: number } | null)[] = [];
		const r = await printBatch('intake_act', ORDERS, {
			onprogress: () => {
				seen.push(batch.progress);
				stopBatch();
			}
		});
		expect(seen).toEqual([{ done: 1, total: 3 }]);
		expect(r).toMatchObject({ sent: 1, stopped: true });
		expect(sentIds()).toEqual([11]);
		expect(batch.progress).toBeNull();
		// Nothing running: stopping does nothing, and the next batch is not affected.
		stopBatch();
		expect((await printBatch('intake_act', ORDERS, {})).sent).toBe(3);
	});

	it('the notices: how many were sent, and the numbers of the failed (five, then «и ещё N»)', () => {
		// At most three notices are on the screen at once: each batch is looked at by itself.
		const shown = (r: Parameters<typeof showBatchResult>[0]) => {
			toast.clear();
			showBatchResult(r);
			return toasts();
		};
		const failed = Array.from({ length: 7 }, (_, i) => ({ number: `№ ${i + 1}`, text: '' }));
		expect(
			shown({ sent: 12, splitActs: 0, failed: [], stopped: false, printer: 'Акты HP' })
		).toEqual([['Отправлено на «Акты HP»: 12', 'success', undefined]]);
		expect(
			shown({
				sent: 3,
				splitActs: 0,
				failed: failed.slice(0, 2),
				stopped: false,
				printer: 'Акты HP'
			})
		).toEqual([
			['Отправлено на «Акты HP»: 3', 'success', undefined],
			['Не напечатаны: № 1, № 2', 'danger', undefined]
		]);
		expect(shown({ sent: 0, splitActs: 0, failed, stopped: false, printer: 'Акты HP' })).toEqual([
			['Не напечатаны: № 1, № 2, № 3, № 4, № 5 и ещё 2', 'danger', undefined]
		]);
		expect(shown({ sent: 0, splitActs: 0, failed: [], stopped: false, printer: null })).toEqual([]);
	});

	it.each([
		['Принтер «Акты HP» не найден', 'Не напечатаны: № 1, № 2. Принтер «Акты HP» не найден'],
		['Нет бумаги', 'Не напечатаны: № 1, № 2. № 1: Принтер «Акты HP» не найден']
	])(
		'показывает общую причину один раз или пояснение для первого заказа, вторая причина — %s',
		(second, message) => {
			showBatchResult({
				sent: 0,
				splitActs: 0,
				printer: 'Акты HP',
				stopped: false,
				failed: [
					{ number: '№ 1', text: 'Принтер «Акты HP» не найден' },
					{ number: '№ 2', text: second }
				]
			});
			expect(toasts()).toEqual([[message, 'danger', undefined]]);
		}
	);

	it('a batch stopped after a failure tells both: how many went to the printer, and which did not', async () => {
		platform.printPdf
			.mockResolvedValueOnce(undefined)
			.mockRejectedValueOnce(new Error('Бумага закончилась'))
			.mockResolvedValueOnce(undefined);
		let done = 0;
		const r = await printBatch('intake_act', [...ORDERS, { id: 14, number: '№ 14' }], {
			onprogress: () => {
				if (++done === 3) stopBatch();
			}
		});
		expect(r).toMatchObject({ sent: 2, stopped: true, printer: 'Акты HP' });
		expect(sentIds()).toEqual([11, 12, 13]);
		showBatchResult(r);
		expect(toasts()).toEqual([
			['Отправлено на «Акты HP»: 2', 'success', undefined],
			['Не напечатаны: № 12. Бумага закончилась', 'danger', undefined]
		]);
	});

	it('учитывает только отправленные акты и добавляет переносы в один итог пачки', async () => {
		documents.documentPdf.mockResolvedValue({ blob: new Blob(['%PDF']), splitActs: 1 });
		platform.printPdf
			.mockResolvedValueOnce(undefined)
			.mockRejectedValueOnce(new Error('Нет бумаги'));
		const result = await printBatch('issue_act', ORDERS);
		expect(platform.printPdf).toHaveBeenCalledTimes(3);
		expect(sentIds()).toEqual([11, 12, 13]);
		expect(toast.items).toHaveLength(0);
		showBatchResult(result);
		expect(toast.items).toHaveLength(2);
		expect(toast.items[0]?.message).toMatch(/Отправлено.*2.*Актов с переносом.*2/);
		expect(toast.items[1]?.message).toBe('Не напечатаны: № 12. Нет бумаги');
		expect(result.splitActs).toBe(2);
	});

	it('предупреждает о переносах один раз при загрузке единого PDF пачки', async () => {
		const file = { blob: new Blob(['%PDF']), filename: 'akt-priema-3.pdf' };
		documents.documentBatchPdf.mockResolvedValueOnce({ ...file, splitActs: 2 });
		URL.createObjectURL = () => 'blob:pdf';
		URL.revokeObjectURL = () => {};
		const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
		try {
			await savePdfBatch('intake_act', [11, 12, 13]);
			expect(documents.documentBatchPdf).toHaveBeenCalledOnce();
			expect(click).toHaveBeenCalledOnce();
			expect(toast.items).toHaveLength(1);
			expect(toast.items[0]?.message).toMatch(/Актов с переносом.*2/);
			toast.clear();
			documents.documentBatchPdf.mockResolvedValueOnce({ ...file, splitActs: 0 });
			await savePdfBatch('intake_act', [21, 22, 23]);
			expect(click).toHaveBeenCalledTimes(2);
			expect(toast.items).toHaveLength(0);
		} finally {
			click.mockRestore();
		}
	});

	it('«Сохранить PDF» of a batch downloads the file under the name the server gave it', async () => {
		documents.documentBatchPdf.mockResolvedValue({
			blob: new Blob(['%PDF']),
			filename: 'naklejka-3.pdf'
		});
		URL.createObjectURL = () => 'blob:pdf';
		URL.revokeObjectURL = () => {};
		const names: string[] = [];
		const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
			this: HTMLAnchorElement
		) {
			names.push(this.download);
		});
		await savePdfBatch('sticker', [11, 12, 13]);
		expect(documents.documentBatchPdf).toHaveBeenCalledWith(
			'sticker',
			[11, 12, 13],
			documentOptions('sticker')
		);
		expect(names).toEqual(['naklejka-3.pdf']);
		click.mockRestore();
	});
});

describe('the sticker of a cell', () => {
	it('cell stickers are labels without an order', () => {
		printSettings.set({ dpi: 600 });
		expect(isLabel('cell_sticker')).toBe(true);
		expect(forOrder('cell_sticker')).toBe(false);
		expect(printerDpi('cell_sticker')).toBe(600);
		expect(documentOptions('cell_sticker').printerDpi).toBe(600);
	});

	it('titles name the cell and the rack', () => {
		const cell = { rackId: 3, shelf: 2, cell: 4, code: 'B-2-4' };
		expect(documentTitle('cell_sticker', cell)).toBe('Наклейка ячейки B-2-4');
		expect(documentTitle('cell_sticker', { rackId: 3, code: 'B' })).toBe('Наклейки шкафа B');
	});

	it('the key of a target tells orders, cells and racks apart', () => {
		expect(targetKey({ orderId: 5 })).toBe('o5');
		expect(targetKey({ rackId: 3, shelf: 2, cell: 4, code: 'x' })).toBe('r3.2.4');
		expect(targetKey({ rackId: 3 })).toBe('r3');
		expect(targetKey({})).toBe('');
	});

	it('the preview queue keeps two cells apart', () => {
		preview.reset();
		const open = (cell: number) =>
			openPreview('cell_sticker', { rackId: 3, shelf: 1, cell, code: 'B' });
		open(1);
		open(2);
		open(2);
		expect(preview.current?.target.cell).toBe(1);
		preview.close();
		expect(preview.current?.target.cell).toBe(2);
		preview.close();
		expect(preview.current).toBeNull();
	});
});

it('различает акт и два чек-листа одного заказа в очереди печати', () => {
	const target = { orderId: 15 };
	openPreview('intake_act', target);
	openPreview('intake_act', { ...target, checklist: 'intake' });
	openPreview('intake_act', { ...target, checklist: 'outgoing' });
	preview.close();
	expect(preview.current?.target.checklist).toBe('intake');
	preview.close();
	expect(preview.current?.target.checklist).toBe('outgoing');
	expect(documentTitle('intake_act', preview.current!.target)).toMatch(/Чек-лист.*выдач.*15/);
	preview.reset();
});

it('запрашивает только первую страницу при предпросмотре сводки без фотографий', async () => {
	const controller = new AbortController();
	const target = { orderId: 42, checklist: 'intake' } as const;
	await previewPages('intake_act', target, controller.signal, '1');
	expect(documents.documentPages).toHaveBeenCalledWith(
		'intake_act',
		target,
		expect.objectContaining({ pages: '1' }),
		controller.signal
	);
});

it('открывает новый предпросмотр по свежей версии после отказа в печати старой', () => {
	const target = { orderId: 15, checklist: 'outgoing', checklistVersion: 6 } as const;
	openPreview('intake_act', target);
	expect(preview.current?.target).toEqual({ orderId: 15, checklist: 'outgoing' });
	expect(target.checklistVersion).toBe(6);
	preview.reset();
});

describe('Наклейки на термопринтере', () => {
	it('явный выбор требует подтверждения. Обычная калибровка и акт идут системному принтеру', async () => {
		const plan = { scope: 'first', user: 7, id: 15, version: 5, automatic: false };
		await printDocuments(['intake_act', 'sticker'], { orderId: 55 }, { thermal: plan });
		expect(platform.printPdf).toHaveBeenCalledTimes(1);
		expect(preview.current?.thermal?.source).toEqual({
			kind: 'orders',
			order_ids: [55],
			pages: '',
			portrait: false
		});
		preview.close();
		await printDocument('calibration', {}, { thermal: plan });
		expect(platform.printPdf).toHaveBeenCalledTimes(2);
		expect(preview.current).toBeNull();
	});
});
it('переход из обычного просмотра на термопринтер сохраняет страницы, выбор заказа и очередь печати', () => {
	const plan = { scope: 'one', user: 1, id: 2, version: 4, automatic: true };
	const target = { rackId: 17 };
	openPreview('cell_sticker', target);
	openPreview('intake_act', { orderId: 14, checklist: 'intake' });
	preview.thermal('cell_sticker', target, plan, '1,3');
	expect(preview.current?.thermal?.source).toEqual({
		kind: 'cells',
		rack_id: 17,
		shelf: null,
		cell: null,
		portrait: false,
		pages: '1,3'
	});
	preview.standard();
	expect(preview.current).toMatchObject({
		standard: true,
		kind: 'cell_sticker',
		target: { rackId: 17 }
	});
	expect(preview.current?.thermal).toBeUndefined();
	preview.close();
	expect(preview.current?.target.checklist).toBe('intake');
});
