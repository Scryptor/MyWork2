import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Block } from '$api/Block';
import { editorOf, templateOf } from '../editor-fixtures.test-helper.js';
import { createSheetDraft, SHEET_CONTEXT } from '../sheet-draft.svelte.js';
import TemplateFileMenu from '../TemplateFileMenu.svelte';
import QrProps from './QrProps.svelte';

const settings = vi.hoisted(() => ({
	status_url: '',
	firm_links: [
		{ id: 'yandex_maps', name: 'Яндекс Карты', url: '', enabled: true },
		{ id: 'telegram', name: 'Telegram', url: '', enabled: true, qr_icon: 'telegram' },
		{ id: 'link_site', name: 'Сайт', url: 'https://example.com', enabled: true },
		{ id: 'link_off', name: 'Старый сайт', url: 'https://example.org', enabled: false }
	]
}));
const features = vi.hoisted(() => ({ firmLinkIconsSupported: true }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		settings,
		get firmLinkIconsSupported() {
			return features.firmLinkIconsSupported;
		}
	}
}));

beforeAll(() => {
	URL.createObjectURL = () => 'blob:qr';
	URL.revokeObjectURL = () => {};
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});
beforeEach(() => {
	settings.firm_links[1]!.url = '';
	features.firmLinkIconsSupported = true;
});

const qr = (link: string): Block => ({
	copies: 'both',
	body: { type: 'qr', link, size_mm: 20, caption: 'Мы в Telegram', align: 'center' }
});

/** Picks `label` in «Откуда ссылка», opened from the keyboard: jsdom does not place the list. */
async function choose(label: string) {
	screen.getByRole('combobox', { name: 'Откуда ссылка' }).focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	await userEvent.click(options.find((o) => o.textContent?.trim() === label)!);
}

function setup(link: string) {
	const editor = editorOf(templateOf('intake_act', [qr(link)]));
	render(QrProps, { editor, path: [0] });
	const body = () => {
		const b = editor.template.blocks[0]!.body;
		if (b.type !== 'qr') throw new Error('not a qr');
		return b;
	};
	return { editor, body };
}

async function beginIcon() {
	const pending = Promise.withResolvers<string>();
	const read = vi
		.spyOn(await import('#lib/qr/icon.js'), 'readIcon')
		.mockReturnValueOnce(pending.promise);
	try {
		await userEvent.upload(
			screen.getByLabelText('Файл значка QR-кода'),
			new File(['png'], 'mark.png', { type: 'image/png' })
		);
		expect(read).toHaveBeenCalledOnce();
	} finally {
		read.mockRestore();
	}
	return async () => {
		pending.resolve('png:AQ==');
		await pending.promise;
		await tick();
	};
}

describe('QrProps', () => {
	it.each(['готово', 'отмена', 'закрытие'] as const)(
		'не позволяет записать прежний черновик, пока читается значок — %s',
		async (end) => {
			const editor = editorOf(templateOf('intake_act', [qr('https://example.org')]));
			const draft = createSheetDraft(editor);
			expect(await draft.begin([0])).toBe(true);
			draft.validate(draft.revision, true);
			expect(draft.canConfirm).toBe(true);
			const write = vi.spyOn(editor, 'saveDraft');
			const view = render(QrProps, {
				props: {
					editor: {
						...editor,
						sheet: draft,
						get template() {
							return draft.template;
						},
						edit: (next) => draft.stage(next)
					},
					path: [0]
				},
				context: new Map([[SHEET_CONTEXT, () => draft]])
			});
			try {
				const finish = await beginIcon();
				expect(draft.readingIcon).toBe(true);
				expect(draft.canConfirm).toBe(false);
				expect(await draft.confirm()).toBe(false);
				expect(write).not.toHaveBeenCalled();
				const leaving = draft.leave();
				expect(draft.asking).toBe(false);
				expect(await leaving).toBe(false);
				if (end === 'отмена') draft.cancel();
				if (end === 'закрытие') view.unmount();
				await tick();
				expect(draft.readingIcon).toBe(end === 'готово');
				await finish();
				expect(draft.readingIcon).toBe(false);
				expect(draft.invalid).toBe(false);
				if (end === 'готово') {
					expect(draft.canConfirm).toBe(false);
					draft.validate(draft.revision, true);
					expect(await draft.confirm()).toBe(true);
					expect(write.mock.calls[0]![0].blocks[0]!.body).toMatchObject({ qr_icon: 'png:AQ==' });
				} else {
					expect(write).not.toHaveBeenCalled();
					expect(draft.template).toEqual(editor.template);
					expect(draft.canConfirm).toBe(end === 'закрытие');
				}
			} finally {
				draft.dispose();
				editor.dispose();
			}
		}
	);

	it('не даёт выгрузить прежнюю наклейку, пока читается значок', async () => {
		const editor = editorOf(templateOf('sticker', [qr('https://example.org')]));
		const api = await import('#lib/api/document-templates.js');
		const legacy = vi.spyOn(api, 'legacyTemplate').mockResolvedValue(null);
		const exportFile = vi
			.spyOn(api, 'exportTemplateFile')
			.mockResolvedValue({ blob: new Blob(), filename: 'qr.mwtemplate' });
		const download = vi
			.spyOn(await import('#lib/platform/download.js'), 'downloadBlob')
			.mockImplementation(() => {});
		try {
			render(QrProps, { editor, path: [0] });
			render(TemplateFileMenu, { editor, onmisfit: vi.fn() });
			const menu = screen.getByRole('button', { name: 'Файл' });
			expect(menu).toBeEnabled();
			const finish = await beginIcon();
			expect(menu).toBeDisabled();
			await finish();
			expect(menu).toBeEnabled();
			expect(editor.template.blocks[0]!.body).toMatchObject({ qr_icon: 'png:AQ==' });
			await userEvent.click(menu);
			await userEvent.click(await screen.findByText('Сохранить в файл…'));
			expect(editor.unsaved).toBe(false);
			expect(exportFile).toHaveBeenCalledOnce();
			expect(download).toHaveBeenCalledOnce();
		} finally {
			exportFile.mockRestore();
			download.mockRestore();
			legacy.mockRestore();
			editor.dispose();
		}
	});

	it('меняет и убирает значок независимо от ссылки, отменяет и повторяет один шаг', async () => {
		const { editor, body } = setup('{ссылка.telegram}');
		const option = (name: string) => screen.getByRole('radio', { name });
		expect(option('Из настроек ссылки')).toBeChecked();
		expect(option('Из настроек ссылки')).toHaveAccessibleDescription('Telegram');
		await userEvent.click(option('ВКонтакте'));
		expect(body().qr_icon).toBe('vk');
		await userEvent.click(option('Яндекс Карты'));
		expect(body().qr_icon).toBe('yandex_maps');
		expect(body().link).toBe('{ссылка.telegram}');
		await userEvent.click(option('Без значка'));
		expect(body().qr_icon).toBe('none');
		editor.undo();
		await tick();
		expect(option('Яндекс Карты')).toBeChecked();
		editor.redo();
		await tick();
		expect(option('Без значка')).toBeChecked();
		await userEvent.click(option('Из настроек ссылки'));
		expect(body()).not.toHaveProperty('qr_icon');
		expect(option('Из настроек ссылки')).toBeChecked();
	});

	it('на старый сервер не отправляет явное отключение', async () => {
		features.firmLinkIconsSupported = false;
		const { body } = setup('{ссылка.telegram}');
		expect(screen.queryByRole('radio', { name: 'Из настроек ссылки' })).toBeNull();
		await userEvent.click(screen.getByRole('radio', { name: 'Telegram' }));
		await userEvent.click(screen.getByRole('radio', { name: 'Без значка' }));
		expect(body()).not.toHaveProperty('qr_icon');
	});

	it('показывает общий значок только для ссылки из списка, включая старое имя', async () => {
		const { body } = setup('{фирма.телеграм}');
		const inherited = () => screen.queryByRole('radio', { name: 'Из настроек ссылки' });
		expect(inherited()).toHaveAccessibleDescription('Telegram');
		await choose('Яндекс Карты');
		expect(inherited()).toBeChecked();
		expect(inherited()).toHaveAccessibleDescription('Без значка');
		await choose('Статус заказа');
		expect(inherited()).toBeNull();
		expect(screen.getByRole('radio', { name: 'Без значка' })).toBeChecked();
		await choose('Своя ссылка');
		expect(inherited()).toBeNull();
		await choose('Telegram');
		expect(inherited()).toBeChecked();
		expect(body()).not.toHaveProperty('qr_icon');
	});

	it.each([
		[new File(['<svg/>'], 'mask.svg', { type: 'image/svg+xml' }), /PNG, JPEG или WebP/],
		[new File([new Uint8Array(5 * 1024 * 1024 + 1)], 'big.png', { type: 'image/png' }), /5 МБ/],
		[new File(['broken'], 'broken.jpg', { type: 'image/jpeg' }), /прочитать/]
	] as const)('сохраняет значок при ошибке чтения файла, пример %#', async (file, error) => {
		const { editor, body } = setup('https://example.org');
		await userEvent.click(screen.getByRole('radio', { name: 'MAX' }));
		const user = userEvent.setup({ applyAccept: false });
		await user.upload(screen.getByLabelText('Файл значка QR-кода'), file);
		expect(await screen.findByRole('alert')).toHaveTextContent(error);
		expect(body().qr_icon).toBe('max');
		editor.undo();
		await tick();
		expect(screen.getByRole('radio', { name: 'Без значка' })).toBeChecked();
		expect(screen.queryByRole('alert')).toBeNull();
	});

	it.each([true, false])(
		'применяет результат только к тому же блоку, замена %s',
		async (replace) => {
			const { editor, body } = setup('https://example.org');
			const finish = await beginIcon();
			if (replace) editor.edit(templateOf('intake_act', [qr('https://example.com')]));
			await tick();
			await finish();
			expect(body().qr_icon).toBe(replace ? undefined : 'png:AQ==');
		}
	);

	it.each([
		['intake_act', true],
		['sticker', true],
		['blank_intake_act', false],
		['cell_sticker', false]
	] as const)(
		'предлагает ссылку на статус только для документа заказа (%s)',
		async (kind, allowed) => {
			const editor = editorOf(templateOf(kind, [qr('{ссылка.telegram}')]));
			render(QrProps, { editor, path: [0] });
			screen.getByRole('combobox', { name: 'Откуда ссылка' }).focus();
			await userEvent.keyboard('{Enter}');
			const options = await screen.findAllByRole('option', { hidden: true });
			expect(options.some((o) => o.textContent?.trim() === 'Статус заказа')).toBe(allowed);
		}
	);

	it('добавляет ссылку конкретного заказа и объясняет, когда код не напечатается', async () => {
		const { body } = setup('{ссылка.telegram}');
		await choose('Статус заказа');
		expect(body().link).toBe('{заказ.ссылка_статуса}');
		expect(body().caption).toBe('Проверить статус заказа');
		expect(screen.getByText(/Сайт для проверки статуса не указан/)).toBeInTheDocument();
		expect(screen.getByRole('link', { name: 'Документы и реквизиты' })).toBeInTheDocument();
		await choose('Своя ссылка');
		expect(body().link).toBe('https://');
	});

	it('выбор своей ссылки начинает адрес с https://, отмена возвращает ссылку мастерской', async () => {
		const { editor, body } = setup('{ссылка.telegram}');
		expect(screen.queryByRole('textbox', { name: 'Ссылка' })).toBeNull();
		await choose('Своя ссылка');
		expect(await screen.findByRole('textbox', { name: 'Ссылка' })).toHaveValue('https://');
		expect(body().link).toBe('https://');
		editor.undo();
		await tick();
		expect(body().link).toBe('{ссылка.telegram}');
		expect(screen.queryByRole('textbox', { name: 'Ссылка' })).toBeNull();
		expect(screen.getByRole('combobox', { name: 'Откуда ссылка' })).toHaveTextContent('Telegram');
	});

	it('a link typed into the firm one stays its own: the field does not go', async () => {
		const { body } = setup('https://a.b');
		const field = screen.getByRole('textbox', { name: 'Ссылка' });
		await userEvent.clear(field);
		await userEvent.type(field, '{{ссылка.telegram}');
		expect(body().link).toBe('{ссылка.telegram}');
		expect(screen.getByRole('textbox', { name: 'Ссылка' })).toBe(field);
		expect(field).toHaveFocus();
		await userEvent.type(field, '?start=1');
		expect(body().link).toBe('{ссылка.telegram}?start=1');
	});

	it('«Своя ссылка» chosen again keeps the link typed', async () => {
		const { body } = setup('https://a.b');
		const field = screen.getByRole('textbox', { name: 'Ссылка' });
		await userEvent.clear(field);
		await userEvent.type(field, '{{ссылка.telegram}');
		await choose('Своя ссылка');
		expect(body().link).toBe('{ссылка.telegram}');
		expect(screen.getByRole('textbox', { name: 'Ссылка' })).toHaveValue('{ссылка.telegram}');
	});

	it('a link chosen in the list hides the field', async () => {
		const { body } = setup('https://a.b');
		await choose('Сайт');
		expect(body().link).toBe('{ссылка.link_site}');
		expect(screen.queryByRole('textbox', { name: 'Ссылка' })).toBeNull();
	});

	it('lists the links of the settings in their order, then «Своя ссылка»', async () => {
		setup('{ссылка.telegram}');
		screen.getByRole('combobox', { name: 'Откуда ссылка' }).focus();
		await userEvent.keyboard('{Enter}');
		const options = await screen.findAllByRole('option', { hidden: true });
		expect(options.map((o) => o.textContent?.trim())).toEqual([
			'Яндекс Карты',
			'Telegram',
			'Сайт',
			'Старый сайт (выключена)',
			'Статус заказа',
			'Своя ссылка'
		]);
	});

	it('a link of an old block that the list lacks is shown by its name, with a hint what to do', () => {
		setup('{фирма.гугл_карты}');
		expect(screen.getByRole('combobox', { name: 'Откуда ссылка' })).toHaveTextContent(
			'Google Карты'
		);
		const settingsLink = screen.getByRole('link', { name: 'Документы и реквизиты' });
		expect(settingsLink.parentElement).toHaveTextContent(
			'Ссылки «Google Карты» нет в списке — выберите другую ссылку или добавьте её в «Документы и реквизиты»',
			{ normalizeWhitespace: true }
		);
		expect(screen.queryByText(/google_maps/)).toBeNull();
	});

	it('a gone link of its own, without a known name, is called by its id', () => {
		setup('{ссылка.link_gone}');
		expect(screen.getByRole('combobox', { name: 'Откуда ссылка' })).toHaveTextContent('link_gone');
		expect(screen.getByText(/Ссылки «link_gone» нет в списке/)).toBeInTheDocument();
	});

	it('a link that is switched off shows a hint with a link to the settings', () => {
		setup('{ссылка.link_off}');
		expect(screen.getByText(/Ссылка выключена — QR-код не печатается/)).toBeInTheDocument();
		expect(screen.getByRole('link', { name: 'Документы и реквизиты' })).toHaveAttribute(
			'href',
			expect.stringContaining('settings/documents')
		);
	});

	it('для своей ссылки есть отдельное поле с ограничением длины и без предупреждения', async () => {
		const { body } = setup('https://a.b');
		expect(screen.getByRole('combobox', { name: 'Откуда ссылка' })).toBeInTheDocument();
		expect(screen.queryByRole('combobox', { name: 'Ссылка' })).toBeNull();
		expect(screen.queryByText(/не печатается/)).toBeNull();
		const field = screen.getByRole('textbox', { name: 'Ссылка' });
		expect(field).toHaveAttribute('maxlength', '500');
		await userEvent.type(field, '/c');
		expect(body().link).toBe('https://a.b/c');
	});

	it('an edit of the size writes size_mm', async () => {
		const { body } = setup('{ссылка.telegram}');
		const field = screen.getByRole('textbox', { name: 'Размер, мм' });
		await userEvent.clear(field);
		await userEvent.type(field, '35');
		expect(body().size_mm).toBe(35);
	});

	it('the caption and the alignment are edited too', async () => {
		const { body } = setup('{ссылка.telegram}');
		const field = screen.getByRole('textbox', { name: 'Подпись под кодом' });
		await userEvent.clear(field);
		await userEvent.type(field, 'Привет');
		await userEvent.click(screen.getByRole('radio', { name: 'Справа' }));
		expect(body().caption).toBe('Привет');
		expect(body().align).toBe('right');
	});

	it('an empty address of the link shows a hint with a link to the settings', () => {
		setup('{ссылка.telegram}');
		expect(screen.getByText(/Ссылка не заполнена — код не печатается/)).toBeInTheDocument();
		expect(screen.getByRole('link', { name: 'Документы и реквизиты' })).toHaveAttribute(
			'href',
			expect.stringContaining('settings/documents')
		);
	});

	it('a filled setting shows no hint', () => {
		settings.firm_links[1]!.url = 'https://t.me/firm';
		setup('{ссылка.telegram}');
		expect(screen.queryByText(/не печатается/)).toBeNull();
	});
});
