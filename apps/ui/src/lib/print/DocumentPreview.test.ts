import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import type { DocumentKind } from '$api/DocumentKind';
import type { DocumentPages } from '$api/DocumentPages';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { resetSession } from '#lib/app/session-reset.js';
import type { DocumentTarget } from '#lib/api/documents.js';
import { __resetHotkeysForTests } from '#lib/design/hotkeys.svelte.js';

// The preview: the pages of a document as pictures from `blob:` addresses, «Сохранить PDF», and «Печать»
// in the desktop program. The addresses go when the preview closes or shows something else; a request
// still on its way then is called off. The server is replaced by `load`.
vi.mock('$app/navigation', () => ({ afterNavigate: () => {} }));
vi.mock('$app/state', () => ({ navigating: { to: null } }));

import DocumentPreview from './DocumentPreviewHarness.test-helper.svelte';
import type { PreviewRequest } from './print.svelte.js';

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

/** Blob addresses as jsdom has none: numbered, the live ones counted. */
let made: string[] = [];
let revoked: string[] = [];
beforeEach(() => {
	made = [];
	revoked = [];
	URL.createObjectURL = (blob: Blob) => {
		const url = `blob:page-${made.length + 1}-${blob.type}`;
		made.push(url);
		return url;
	};
	URL.revokeObjectURL = (url: string) => void revoked.push(url);
});
afterEach(() => {
	vi.clearAllMocks();
	__resetHotkeysForTests();
});
const live = () => made.filter((u) => !revoked.includes(u));

const pages = (n: number, width_mm = 210, height_mm = 297): DocumentPages => ({
	checklist_version: null,
	barcode_text_only: false,
	split_acts: 0,
	qr_min_size_mm: null,
	standard_fallback: false,
	dpi: 110,
	layout: 'two_per_a4',
	width_mm,
	height_mm,
	pages: Array.from({ length: n }, () => 'iVBORw0KGgo=')
});

/** A request that answers when told to, with the signal it was given. */
function later() {
	const calls: { kind: DocumentKind; signal: AbortSignal; answer: (p: DocumentPages) => void }[] =
		[];
	const load = vi.fn(
		(kind: DocumentKind, _target: DocumentTarget, signal: AbortSignal) =>
			new Promise<DocumentPages>((answer) => calls.push({ kind, signal, answer }))
	);
	return { load, calls };
}

const request = (over: Partial<PreviewRequest> = {}): PreviewRequest => ({
	kind: 'intake_act',
	target: { orderId: 42 },
	kinds: ['intake_act'],
	...over
});

describe('the preview', () => {
	it('показывает размер QR-кода рядом с другими предупреждениями и разрешает печать', async () => {
		const print = vi.fn();
		const sticker = request({ kind: 'sticker', kinds: ['sticker'] });
		const view = render(DocumentPreview, {
			request: sticker,
			load: async () => ({ ...pages(1, 58, 40), barcode_text_only: true, qr_min_size_mm: 19 }),
			save: vi.fn(),
			print,
			onclose: vi.fn()
		});
		await screen.findByText(/Штрихкод не помещается/);
		expect(
			screen.getByText(/QR-код может не считываться.*19 мм.*сократите ссылку/)
		).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Сохранить PDF' })).toBeEnabled();
		await userEvent.click(screen.getByRole('button', { name: 'Печать' }));
		expect(print).toHaveBeenCalledWith('sticker', sticker.target, { noPreview: true });

		// В ответах старого сервера размер QR-кода отсутствует.
		const older = pages(2, 58, 40);
		Reflect.deleteProperty(older, 'qr_min_size_mm');
		await view.rerender({
			request: { ...sticker, target: { orderId: 43 } },
			load: async () => older
		});
		await screen.findByRole('img', { name: 'Страница 1 из 2' });
		expect(screen.queryByText(/QR-код может не считываться/)).toBeNull();
	});

	it('warns when a barcode only prints as text or a saved template fails', async () => {
		render(DocumentPreview, {
			request: request({ kind: 'cell_sticker', kinds: ['cell_sticker'], target: { rackId: 7 } }),
			load: async () => ({ ...pages(1, 40, 30), barcode_text_only: true, standard_fallback: true }),
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		expect(await screen.findByText(/Штрихкод не помещается/)).toBeInTheDocument();
		expect(screen.getByText(/Использован стандартный шаблон/)).toBeInTheDocument();
	});

	it('shows the pages of the document as pictures of blob addresses', async () => {
		render(DocumentPreview, {
			request: request(),
			load: async () => pages(2),
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		expect(screen.getByRole('dialog', { name: 'Акт приёма · № 42' })).toBeInTheDocument();
		const first = await screen.findByRole('img', { name: 'Страница 1 из 2' });
		expect(first).toHaveAttribute('src', 'blob:page-1-image/png');
		expect(screen.getByRole('img', { name: 'Страница 2 из 2' })).toHaveAttribute(
			'src',
			'blob:page-2-image/png'
		);
	});

	it('frees every address when it closes', async () => {
		const view = render(DocumentPreview, {
			request: request(),
			load: async () => pages(2),
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		await screen.findByRole('img', { name: 'Страница 2 из 2' });
		expect(live()).toHaveLength(2);
		await view.rerender({ request: null });
		expect(live()).toEqual([]);
	});

	it('another document frees the pages of the one before and asks for its own', async () => {
		const { load, calls } = later();
		render(DocumentPreview, {
			request: request({ kinds: ['intake_act', 'sticker'] }),
			load,
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		await waitFor(() => expect(calls).toHaveLength(1));
		calls[0]!.answer(pages(1));
		await screen.findByRole('img', { name: 'Страница 1 из 1' });

		const box = screen.getByRole('combobox', { name: 'Документ' });
		box.focus();
		await userEvent.keyboard('{Enter}');
		const sticker = (await screen.findAllByRole('option', { hidden: true })).find(
			(o) => o.textContent?.trim() === 'Наклейка'
		)!;
		await userEvent.click(sticker);
		await waitFor(() => expect(calls).toHaveLength(2));
		expect(calls[1]!.kind).toBe('sticker');
		expect(live()).toEqual([]);
		expect(screen.queryByRole('img')).toBeNull();
		calls[1]!.answer(pages(1, 58, 40));
		await screen.findByRole('img', { name: 'Страница 1 из 1' });
		expect(live()).toHaveLength(1);
	});

	it('closed before the answer: the request is called off and its late answer makes no address', async () => {
		const { load, calls } = later();
		const view = render(DocumentPreview, {
			request: request(),
			load,
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		await waitFor(() => expect(calls).toHaveLength(1));
		await view.rerender({ request: null });
		expect(calls[0]!.signal.aborted).toBe(true);
		calls[0]!.answer(pages(1));
		await Promise.resolve();
		expect(made).toEqual([]);
	});

	it('a failure is said with «Повторить», which asks again', async () => {
		const load = vi
			.fn<(k: DocumentKind, t: DocumentTarget, s: AbortSignal) => Promise<DocumentPages>>()
			.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи с сервером', null))
			.mockResolvedValueOnce(pages(1));
		render(DocumentPreview, {
			request: request(),
			load,
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		expect(await screen.findByText('Нет связи с сервером')).toBeInTheDocument();
		await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		await screen.findByRole('img', { name: 'Страница 1 из 1' });
	});

	it('запоздавшая картинка не появляется после завершения сеанса', async () => {
		const response = Promise.withResolvers<DocumentPages>();
		render(DocumentPreview, {
			request: request(),
			load: () => response.promise,
			save: vi.fn(),
			print: null,
			onclose: vi.fn()
		});
		resetSession();
		response.resolve({ ...pages(2), split_acts: 1 });
		await response.promise;
		expect(made).toEqual([]);
		expect(screen.queryByText(/Два экземпляра не поместились/)).toBeNull();
	});

	it('после смены сеанса старый отказ не меняет сохранение нового акта', async () => {
		const first = Promise.withResolvers<void>();
		const second = Promise.withResolvers<void>();
		const save = vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
		const view = render(DocumentPreview, {
			request: request(),
			load: async () => pages(1),
			save,
			print: null,
			onclose: vi.fn()
		});
		const button = () => screen.getByRole('button', { name: /Сохранить PDF/ });
		await screen.findByRole('img', { name: 'Страница 1 из 1' });
		await userEvent.click(button());
		expect(button()).toHaveAttribute('aria-busy', 'true');
		resetSession();
		await view.rerender({ request: null });
		await view.rerender({ request: request() });
		await screen.findByRole('img', { name: 'Страница 1 из 1' });
		expect(button()).not.toHaveAttribute('aria-busy');
		await userEvent.click(button());
		expect(save).toHaveBeenCalledTimes(2);
		first.reject(new ApiError(400, 'validation', 'Отказ старого заказа', null));
		await first.promise.catch(() => {});
		expect(screen.queryByText('Отказ старого заказа')).toBeNull();
		expect(button()).toHaveAttribute('aria-busy', 'true');
		second.resolve();
		await waitFor(() => expect(button()).not.toHaveAttribute('aria-busy'));
	});

	it('«Сохранить PDF» saves the document shown', async () => {
		const save = vi.fn(async () => {});
		render(DocumentPreview, {
			request: request({ kind: 'issue_act', kinds: ['issue_act'], target: { orderId: 7 } }),
			load: async () => pages(1),
			save,
			print: null,
			onclose: () => {}
		});
		await userEvent.click(screen.getByRole('button', { name: 'Сохранить PDF' }));
		// The whole document: no pages chosen.
		expect(save).toHaveBeenCalledWith('issue_act', { orderId: 7 }, undefined);
	});

	it('«Печать» is only in the program: it closes the preview and prints', async () => {
		const print = vi.fn();
		const onclose = vi.fn();
		const view = render(DocumentPreview, {
			request: request(),
			load: async () => pages(1),
			save: vi.fn(),
			print: null,
			onclose
		});
		expect(screen.queryByRole('button', { name: 'Печать' })).toBeNull();
		await view.rerender({ print });
		await userEvent.click(screen.getByRole('button', { name: 'Печать' }));
		expect(onclose).toHaveBeenCalled();
		// Without a printer the preview is not opened again: printing says so instead.
		expect(print).toHaveBeenCalledWith('intake_act', { orderId: 42 }, { noPreview: true });
	});

	it('предупреждает о переносе исходной пары и сохраняет выбор страниц', async () => {
		const warning = /Два экземпляра не поместились на одном листе/;
		const save = vi.fn();
		const view = render(DocumentPreview, {
			request: request({ copies: 2 }),
			load: async () => ({
				...pages(4, 297, 210),
				layout: 'two_across',
				split_acts: 1,
				standard_fallback: true
			}),
			print: vi.fn(),
			save,
			onclose: vi.fn()
		});
		expect(await screen.findByText('Листов 8 · экземпляров 4')).toBeVisible();
		expect(screen.getByText(warning)).toBeVisible();
		expect(screen.getByText(/Использован стандартный шаблон/)).toBeVisible();
		for (const i of [2, 3, 4])
			await userEvent.click(screen.getByRole('checkbox', { name: 'Страница ' + i }));
		expect(screen.getByText('Листов 2 · выбраны отдельные страницы')).toBeVisible();
		expect(screen.getByText(warning)).toBeVisible();
		await userEvent.click(screen.getByRole('button', { name: 'Сохранить PDF' }));
		expect(save).toHaveBeenCalledExactlyOnceWith('intake_act', { orderId: 42 }, '1');

		const previous = { ...pages(3), layout: 'two_across' as const };
		Reflect.deleteProperty(previous, 'split_acts');
		await view.rerender({
			request: request({ target: { orderId: 43 } }),
			load: async () => previous
		});
		await screen.findByRole('img', { name: 'Страница 1 из 3' });
		expect(screen.queryByText(warning)).toBeNull();
	});

	it('считает листы и экземпляры по фактической раскладке и передаёт разовый выбор', async () => {
		const print = vi.fn();
		render(DocumentPreview, {
			request: request({ copies: 2 }),
			load: async () => pages(1),
			print,
			onclose: vi.fn()
		});
		expect(await screen.findByText('Листов 2 · экземпляров 4')).toBeInTheDocument();
		const copies = screen.getByRole('textbox', { name: 'Копий акта' });
		await userEvent.clear(copies);
		await userEvent.type(copies, '3');
		expect(screen.getByText('Листов 3 · экземпляров 6')).toBeInTheDocument();
		await userEvent.click(screen.getByRole('button', { name: 'Печать' }));
		expect(print).toHaveBeenCalledWith(
			'intake_act',
			{ orderId: 42 },
			{ noPreview: true, copies: 3 }
		);
	});

	it('после выбора одного акта не предлагает умножить его на число копий', async () => {
		const print = vi.fn();
		const target = { orderId: 42, intakeCopies: 1 } as const;
		render(DocumentPreview, {
			request: request({ target }),
			load: async () => ({ ...pages(1), layout: 'one_per_page' }),
			print,
			onclose: vi.fn()
		});
		expect(await screen.findByText('Листов 1 · экземпляров 1')).toBeInTheDocument();
		expect(screen.queryByRole('textbox', { name: 'Копий акта' })).toBeNull();
		await userEvent.click(screen.getByRole('button', { name: 'Печать' }));
		expect(print).toHaveBeenCalledWith('intake_act', target, { noPreview: true });
	});

	it('учитывает несколько страниц в одном экземпляре', async () => {
		render(DocumentPreview, {
			request: request({ copies: 2 }),
			load: async () => ({ ...pages(3), layout: 'one_per_page' }),
			print: vi.fn(),
			onclose: vi.fn()
		});
		expect(await screen.findByText('Листов 6 · экземпляров 2')).toBeInTheDocument();
		await userEvent.click(screen.getByRole('checkbox', { name: 'Страница 2' }));
		expect(screen.getByText('Листов 4 · выбраны отдельные страницы')).toBeInTheDocument();
	});

	const ctrlP = (repeat = false) => {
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

	it('Ctrl/⌘P while it is open is its own «Печать»; in a browser the key is only taken', async () => {
		const print = vi.fn();
		const onclose = vi.fn();
		const view = render(DocumentPreview, {
			request: request(),
			load: async () => pages(1),
			save: vi.fn(),
			print,
			onclose
		});
		expect(ctrlP().defaultPrevented).toBe(true);
		expect(ctrlP(true).defaultPrevented).toBe(true);
		expect(onclose).toHaveBeenCalledOnce();
		expect(print).toHaveBeenCalledExactlyOnceWith(
			'intake_act',
			{ orderId: 42 },
			{ noPreview: true }
		);

		await view.rerender({ print: null });
		onclose.mockClear();
		// The browser's printing of the page does not open over the preview either.
		expect(ctrlP().defaultPrevented).toBe(true);
		expect(onclose).not.toHaveBeenCalled();

		await view.rerender({ request: null });
		expect(ctrlP().defaultPrevented).toBe(false);
	});

	it('a page that is not a picture is said; the pages made before it are freed', async () => {
		const unhandled = vi.fn();
		process.on('unhandledRejection', unhandled);
		try {
			render(DocumentPreview, {
				request: request(),
				load: async () => ({ ...pages(1), pages: ['iVBORw0KGgo=', '%%% не base64 %%%'] }),
				save: vi.fn(),
				print: null,
				onclose: () => {}
			});
			expect(await screen.findByText('Не удалось показать страницы документа')).toBeInTheDocument();
			expect(made).toHaveLength(1);
			expect(live()).toEqual([]);
			expect(screen.queryByRole('img')).toBeNull();
			await new Promise((r) => setTimeout(r, 0));
			expect(unhandled).not.toHaveBeenCalled();
		} finally {
			process.off('unhandledRejection', unhandled);
		}
	});

	/** Everything put on the page while `run` runs: the sources of pictures and the texts. */
	async function added(run: () => Promise<void>) {
		const seen: string[] = [];
		const watch = new MutationObserver((records) => {
			for (const r of records)
				for (const node of r.addedNodes) {
					if (!(node instanceof Element)) continue;
					seen.push(node.textContent ?? '');
					for (const img of [node, ...node.querySelectorAll('img')])
						if (img instanceof HTMLImageElement) seen.push(img.getAttribute('src') ?? '');
				}
		});
		watch.observe(document.body, { childList: true, subtree: true });
		await run();
		await new Promise((r) => setTimeout(r, 0));
		watch.disconnect();
		return seen;
	}

	it('opened again, it never shows the pages of before, freed already', async () => {
		const load = vi
			.fn<(k: DocumentKind, t: DocumentTarget, s: AbortSignal) => Promise<DocumentPages>>()
			.mockResolvedValueOnce(pages(1))
			.mockReturnValue(new Promise<DocumentPages>(() => {}));
		const view = render(DocumentPreview, {
			request: request(),
			load,
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		await screen.findByRole('img', { name: 'Страница 1 из 1' });
		await view.rerender({ request: null });
		expect(revoked).toEqual(['blob:page-1-image/png']);
		const seen = await added(async () => {
			await view.rerender({ request: request({ kind: 'issue_act', kinds: ['issue_act'] }) });
			await screen.findByLabelText('Документ готовится…');
		});
		expect(seen.filter((s) => s.startsWith('blob:'))).toEqual([]);
	});

	it('opened again, it never shows the failure of before', async () => {
		const load = vi
			.fn<(k: DocumentKind, t: DocumentTarget, s: AbortSignal) => Promise<DocumentPages>>()
			.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи с сервером', null))
			.mockReturnValue(new Promise<DocumentPages>(() => {}));
		const view = render(DocumentPreview, {
			request: request(),
			load,
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		await screen.findByText('Нет связи с сервером');
		await view.rerender({ request: null });
		const seen = await added(async () => {
			await view.rerender({ request: request() });
			await screen.findByLabelText('Документ готовится…');
		});
		expect(seen.filter((s) => s.includes('Нет связи'))).toEqual([]);
	});

	it('names a sample and a document without an order', () => {
		const view = render(DocumentPreview, {
			request: request({ target: {} }),
			load: () => new Promise<DocumentPages>(() => {}),
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		expect(screen.getByRole('dialog', { name: 'Образец · Акт приёма' })).toBeInTheDocument();
		view.unmount();
		render(DocumentPreview, {
			request: request({ kind: 'blank_intake_act', kinds: ['blank_intake_act'], target: {} }),
			load: () => new Promise<DocumentPages>(() => {}),
			save: vi.fn(),
			print: null,
			onclose: () => {}
		});
		expect(screen.getByRole('dialog', { name: 'Пустой акт приёма' })).toBeInTheDocument();
	});

	describe('the pages to print', () => {
		const uncheck = async (...names: string[]) => {
			for (const name of names)
				await userEvent.click(await screen.findByRole('checkbox', { name }));
		};

		it('a document of two pages has a check box for each, both checked', async () => {
			render(DocumentPreview, {
				request: request(),
				load: async () => pages(2),
				save: vi.fn(),
				print: null,
				onclose: () => {}
			});
			expect(await screen.findByRole('checkbox', { name: 'Страница 1' })).toBeChecked();
			expect(screen.getByRole('checkbox', { name: 'Страница 2' })).toBeChecked();
			expect(screen.getAllByRole('checkbox')).toHaveLength(2);
		});

		it('«Печать» prints only the checked pages', async () => {
			const print = vi.fn();
			render(DocumentPreview, {
				request: request(),
				load: async () => pages(2),
				save: vi.fn(),
				print,
				onclose: vi.fn()
			});
			await uncheck('Страница 2');
			await userEvent.click(screen.getByRole('button', { name: 'Печать' }));
			expect(print).toHaveBeenCalledWith(
				'intake_act',
				{ orderId: 42 },
				{ noPreview: true, pages: '1' }
			);
		});

		it('«Сохранить PDF» saves only the checked pages', async () => {
			const save = vi.fn(async () => {});
			render(DocumentPreview, {
				request: request(),
				load: async () => pages(2),
				save,
				print: null,
				onclose: () => {}
			});
			await uncheck('Страница 2');
			await userEvent.click(screen.getByRole('button', { name: 'Сохранить PDF' }));
			expect(save).toHaveBeenCalledWith('intake_act', { orderId: 42 }, '1');
		});

		it('nothing checked: neither «Печать» nor «Сохранить PDF», and Ctrl/⌘P prints nothing', async () => {
			const print = vi.fn();
			const onclose = vi.fn();
			render(DocumentPreview, {
				request: request(),
				load: async () => pages(2),
				save: vi.fn(),
				print,
				onclose
			});
			await uncheck('Страница 1', 'Страница 2');
			expect(screen.getByRole('button', { name: 'Печать' })).toBeDisabled();
			expect(screen.getByRole('button', { name: 'Сохранить PDF' })).toBeDisabled();
			expect(ctrlP().defaultPrevented).toBe(true);
			expect(print).not.toHaveBeenCalled();
			expect(onclose).not.toHaveBeenCalled();
		});

		it('a document of one page has no check boxes', async () => {
			render(DocumentPreview, {
				request: request(),
				load: async () => pages(1),
				save: vi.fn(),
				print: null,
				onclose: () => {}
			});
			await screen.findByRole('img', { name: 'Страница 1 из 1' });
			expect(screen.queryByRole('checkbox')).toBeNull();
		});

		it('another document comes with every page checked', async () => {
			const save = vi.fn(async () => {});
			const view = render(DocumentPreview, {
				request: request(),
				load: async () => pages(2),
				save,
				print: null,
				onclose: () => {}
			});
			await uncheck('Страница 2');
			await view.rerender({ request: request({ kind: 'issue_act', kinds: ['issue_act'] }) });
			await screen.findByRole('img', { name: 'Страница 2 из 2' });
			expect(screen.getByRole('checkbox', { name: 'Страница 2' })).toBeChecked();
			await userEvent.click(screen.getByRole('button', { name: 'Сохранить PDF' }));
			expect(save).toHaveBeenCalledWith('issue_act', { orderId: 42 }, undefined);
		});
	});
});

it('передаёт в PDF и на принтер версию показанного чек-листа и предлагает обновить страницы при конфликте', async () => {
	const target = { orderId: 42, checklist: 'outgoing' } as const;
	const save = vi
		.fn(async () => {})
		.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменён', null));
	const print = vi.fn();
	let version = 5;
	const load = async () => ({ ...pages(version === 5 ? 2 : 3), checklist_version: version });
	render(DocumentPreview, { request: request({ target }), load, print, save, onclose: vi.fn() });
	await screen.findByRole('img', { name: 'Страница 2 из 2' });
	version++;
	await userEvent.click(screen.getByRole('button', { name: 'Сохранить PDF' }));
	expect(save).toHaveBeenCalledWith('intake_act', { ...target, checklistVersion: 5 }, undefined);
	await userEvent.click(await screen.findByRole('button', { name: 'Обновить предпросмотр' }));
	await screen.findByRole('img', { name: 'Страница 3 из 3' });
	await userEvent.click(screen.getByRole('button', { name: 'Печать' }));
	expect(print).toHaveBeenCalledWith(
		'intake_act',
		{ ...target, checklistVersion: 6 },
		{ noPreview: true }
	);
});

it('при недоступной фотографии открывает, сохраняет и печатает только сводку проверки', async () => {
	const target = { orderId: 42, checklist: 'outgoing' } as const;
	const save = vi.fn(async () => {});
	const print = vi.fn();
	const load = async (
		_kind: DocumentKind,
		t: DocumentTarget,
		_signal: AbortSignal,
		selection?: string
	) => {
		if (t.orderId === 42 && selection !== '1')
			throw new ApiError(422, 'validation', 'Фото не найдено', null);
		return { ...pages(selection === '1' ? 1 : 2), layout: 'one_per_page' as const };
	};
	const view = render(DocumentPreview, {
		request: request({ target }),
		load,
		print,
		save,
		onclose: vi.fn()
	});
	await screen.findByText('Фото не найдено');
	expect(screen.getByRole('button', { name: 'Сохранить PDF' })).toBeDisabled();
	expect(screen.getByRole('button', { name: 'Печать' })).toBeDisabled();
	await userEvent.click(screen.getByRole('button', { name: 'Открыть только сводку' }));
	await screen.findByRole('img', { name: 'Страница 1 из 1' });
	expect(screen.getByText('Сводка без фотографий')).toBeInTheDocument();
	await userEvent.click(screen.getByRole('button', { name: 'Сохранить PDF' }));
	expect(save).toHaveBeenCalledWith('intake_act', target, '1');
	await userEvent.click(screen.getByRole('button', { name: 'Печать' }));
	expect(print).toHaveBeenCalledWith('intake_act', target, { noPreview: true, pages: '1' });
	await view.rerender({ request: request({ target: { orderId: 43, checklist: 'outgoing' } }) });
	await screen.findByRole('img', { name: 'Страница 2 из 2' });
	expect(screen.queryByText('Сводка без фотографий')).toBeNull();
});
