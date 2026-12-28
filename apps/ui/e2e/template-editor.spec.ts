import {
	expect,
	test as base,
	type APIRequestContext,
	type Locator,
	type Page,
	type PlaywrightWorkerArgs,
	type TestInfo
} from '@playwright/test';
import { readFile } from 'node:fs/promises';
import type { TemplateFile } from '$api/TemplateFile';
import type { AppSettings } from '$api/AppSettings';
import type { Block } from '$api/Block';
import type { DocumentKind } from '$api/DocumentKind';
import type { DocumentTemplate } from '$api/DocumentTemplate';
import type { LoginResponse } from '$api/LoginResponse';
import type { Role } from '$api/Role';
import type { TermsDraft } from '$api/TermsDraft';
import type { Template } from '$api/Template';
import type { User } from '$api/User';
import { ownOrigin } from './support/fresh';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD, createOrder, uniq } from './support/api';
import { mod, orderPanel, signIn } from './support/ui';

// The template editor (plan 7.1): opened from «Документы и реквизиты», blocks added and typed into are
// saved by themselves, Ctrl/⌘Z outside the fields undoes the template's edit, «Сбросить к стандартному»
// makes it standard again. Templates are the server's, shared by every test on it: each browser edits its
// own document (the projects may run at once), and the standard one is put back after every test.
// The templates are one per base, and the printing specs (print, bulk-print) render the acts and stickers of
// the server of 4173: so the editor has a server of its own per engine, and no spec of printing sees a
// template made here (or the editor one made there).
const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('templates', browserName))
});

test.use({ screen: { width: 1280, height: 720 }, viewport: { width: 1280, height: 720 } });

const KINDS: Record<string, { kind: DocumentKind; name: string }> = {
	chromium: { kind: 'warranty_intake_act', name: 'Акт приёма по гарантии' },
	webkit: { kind: 'warranty_issue_act', name: 'Акт выдачи после гарантии' }
};
const documentOf = (info: TestInfo) => KINDS[info.project.name] ?? KINDS.chromium!;

async function fileMenu(page: Page, action: 'Сохранить в файл…' | 'Загрузить из файла…') {
	await page.getByRole('button', { name: 'Файл', exact: true }).click();
	await page.getByRole('menuitem', { name: action }).click();
}

async function pickFile(page: Page, file: string | Buffer) {
	const pending = page.waitForEvent('filechooser');
	await fileMenu(page, 'Загрузить из файла…');
	await (
		await pending
	).setFiles(
		typeof file === 'string'
			? file
			: {
					name: 'акт.mwtemplate',
					mimeType: 'application/json',
					buffer: file
				}
	);
}

async function fetchTemplate(request: APIRequestContext, kind: DocumentKind) {
	const response = await request.get(`/api/v1/document-templates/${kind}`);
	expect(response.ok()).toBe(true);
	return (await response.json()) as DocumentTemplate;
}

const textsOf = (t: Template): string[] =>
	t.blocks.flatMap((b) => {
		if (b.body.type === 'text') return [b.body.text];
		if (b.body.type === 'columns')
			return b.body.columns.flat().flatMap((i) => (i.body.type === 'text' ? [i.body.text] : []));
		return [];
	});

// До появления первого листа браузер загружает редактор, ждёт рендер и декодирует PNG.
// После правки в очереди может ещё строиться предыдущая версия.
const previewTimeout = 15_000;

const props = (page: Page) => page.getByRole('region', { name: 'Свойства' });
/** The blocks of the template of a kind, flattened, in reading order. */
const allBlocks = (t: Template): Block[] =>
	t.blocks.flatMap((b) => (b.body.type === 'columns' ? [b, ...b.body.columns.flat()] : [b]));

const blocks = (page: Page) => page.getByRole('region', { name: 'Блоки' });
/** A row of the list of blocks: its button is named as the row reads, «Текст · …». */
const item = (page: Page, label: string) =>
	blocks(page).getByRole('button', { name: label, exact: true });

async function openPanels(page: Page) {
	await page.getByRole('button', { name: 'Блоки', exact: true }).click();
	await page.getByRole('button', { name: 'Свойства', exact: true }).click();
}

async function openEditor(page: Page, info: TestInfo) {
	const { kind } = documentOf(info);
	await page.goto(`/templates/${kind}`);
	await openPanels(page);
	await expect(blocks(page).getByRole('button', { name: 'Страница', exact: true })).toBeVisible();
}

/** A choice of a segmented control. */
async function choose(radio: Locator) {
	await radio.click();
	await expect(radio).toBeChecked();
}

/** «Добавить блок» → the type; the new block is chosen. */
async function addBlock(page: Page, type: string) {
	const trigger = blocks(page).getByRole('button', { name: 'Добавить блок' });
	await trigger.click();
	await page.getByRole('menuitem', { name: type, exact: true }).click();
	// Меню возвращает фокус на кнопку уже после появления свойств блока.
	// Если начать ввод раньше, WebKit может оставить исходное значение.
	await expect(trigger).toBeFocused();
	await expect(props(page).getByRole('heading', { name: type, exact: true })).toBeVisible();
}

/** «Добавить блок» → «Текст», with `text` typed into it. */
async function addText(page: Page, text: string) {
	await addBlock(page, 'Текст');
	const field = page
		.getByRole('region', { name: 'Свойства' })
		.getByRole('textbox', { name: 'Текст', exact: true });
	await expect(field).toHaveValue('Текст');
	await field.fill(text);
}

/**
 * The standard template of this browser's document, put back after every test.
 * Retried: the page's autosave may commit between the read and the write (409); a late
 * autosave after the restore gets a 409 itself and changes nothing.
 */
async function restoreStandard(request: APIRequestContext, kind: DocumentKind) {
	await expect(async () => {
		const current = await fetchTemplate(request, kind);
		const response = await request.put(`/api/v1/document-templates/${kind}`, {
			data: { template: current.standard, version: current.version }
		});
		expect(response.status(), await response.text()).toBe(200);
	}).toPass({ timeout: 15_000 });
}

test('предупреждение на наклейке исчезает при увеличении QR-кода до рекомендованного размера', async ({
	page,
	request
}) => {
	const kind = 'sticker';
	const current = await fetchTemplate(request, kind);
	const link = `https://example.test/status/${uniq('qr')}/${'a'.repeat(48)}`;
	const qr: Block = {
		copies: 'both',
		body: { type: 'qr', link, size_mm: 10, caption: '', align: 'center' }
	};
	const saved = await request.put(`/api/v1/document-templates/${kind}`, {
		data: { template: { ...current.standard, blocks: [qr] }, version: current.version }
	});
	expect(saved.status(), await saved.text()).toBe(200);
	try {
		await page.goto(`/templates/${kind}`);
		await blocks(page)
			.getByRole('button', { name: /^QR-код/ })
			.click();
		const preview = page.getByRole('region', { name: 'Превью' });
		const warning = preview.getByText(/QR-код может не считываться/);
		await expect(warning).toBeVisible();
		const minimum = (await warning.innerText()).match(/(\d+) мм/)?.[1];
		expect(Number(minimum)).toBeGreaterThan(10);
		const image = preview.getByRole('img', { name: 'Страница 1 из 1' });
		const before = await image.getAttribute('src');
		await props(page).getByRole('textbox', { name: 'Размер, мм' }).fill(minimum!);
		await expect(warning).toHaveCount(0);
		await expect(image).not.toHaveAttribute('src', before!);
		await expect(image).toBeVisible();
	} finally {
		await restoreStandard(request, kind);
	}
});

test.describe('выделенная строка на листе', () => {
	test.afterEach(({ request }, info) => restoreStandard(request, documentOf(info).kind));

	const figures = (page: Page) => page.getByRole('region', { name: 'Превью' }).getByRole('figure');
	const selected = (page: Page) => figures(page).getByRole('button', { pressed: true });
	const row = (page: Page, n: number) =>
		props(page).getByRole('group', { name: 'Строка ' + n, exact: true });
	const button = (page: Page, name: string) =>
		page.getByRole('main').getByRole('button', { name, exact: true });
	const loaded = (page: Page) => expect(figures(page).getByRole('button').first()).toBeVisible();
	async function pair(page: Page, n: number, label = 'Клиент') {
		await loaded(page);
		await expect(selected(page)).toHaveCount(2);
		for (const role of ['сервиса', 'клиента']) {
			await expect(
				figures(page).getByRole('button', {
					name: 'Название · Строка ' + n + ' · ' + label + ' · Экземпляр ' + role,
					pressed: true,
					exact: true
				})
			).toHaveCount(1);
		}
	}
	async function start(page: Page, info: TestInfo) {
		const { kind } = documentOf(info);
		const n = kind === 'warranty_issue_act' ? 3 : 2;
		await page.goto('/templates/' + kind);
		await figures(page)
			.getByRole('button', { name: /Название · Строка \d+ · Клиент · Экземпляр клиента/ })
			.click();
		await pair(page, n);
		await button(page, 'Свойства').click();
		return n;
	}

	test('удаление выше, отмена и повтор сохраняют выбор, удаление выбранной строки его снимает', async ({
		page
	}, info) => {
		const n = await start(page, info);
		await row(page, 1).getByRole('button', { name: 'Удалить строку' }).click();
		await pair(page, n - 1);
		await button(page, 'Отменить').click();
		await pair(page, n);
		await button(page, 'Повторить').click();
		await pair(page, n - 1);
		await row(page, n - 1)
			.getByRole('button', { name: 'Удалить строку' })
			.click();
		await loaded(page);
		await expect(selected(page)).toHaveCount(0);
		await button(page, 'Отменить').click();
		await pair(page, n - 1);
	});

	test('после перестановки в черновике Esc и сохранение возвращают выбор соответствующей версии', async ({
		page
	}, info) => {
		const n = await start(page, info);
		const move = async () => {
			await button(page, 'Править на листе').click();
			await expect(button(page, 'Сохранить')).toBeEnabled();
			await props(page).getByRole('button', { name: 'Переместить „Клиент“' }).press('ArrowDown');
			await pair(page, n + 1);
		};
		let writes = 0;
		page.on('request', (req) => {
			if (req.method() === 'PUT') writes++;
		});
		await move();
		await page.keyboard.press('Escape');
		await pair(page, n);
		expect(writes).toBe(0);
		await move();
		await button(page, 'Сохранить').click();
		await expect(button(page, 'Сохранить')).toBeHidden();
		await pair(page, n + 1);
		expect(writes).toBe(1);
		await button(page, 'Отменить').click();
		await pair(page, n);
		await button(page, 'Повторить').click();
		await pair(page, n + 1);
	});

	test('одинаковые строки различаются при перестановке даже без изменения данных', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		const before = await fetchTemplate(request, kind);
		const table = before.template.blocks.find((b) => b.body.type === 'fields')!.body;
		if (table.type !== 'fields') throw Error('Нет таблицы');
		const i = table.rows.findIndex((r) => r.label === 'Клиент');
		table.rows[i + 1] = { ...table.rows[i]! };
		const update = await request.put('/api/v1/document-templates/' + kind, {
			data: { template: before.template, version: before.version }
		});
		expect(update.ok()).toBe(true);
		await page.goto('/templates/' + kind);
		await figures(page)
			.getByRole('button', { name: /Название · Строка \d+ · Клиент · Экземпляр клиента/ })
			.first()
			.click();
		await pair(page, i + 1);
		await button(page, 'Свойства').click();
		await props(page)
			.getByRole('button', { name: 'Переместить „Клиент“' })
			.first()
			.press('ArrowDown');
		await pair(page, i + 2);
		await row(page, i + 2)
			.getByRole('textbox', { name: 'Название' })
			.fill('Заказчик');
		await pair(page, i + 2, 'Заказчик');
	});

	test('импорт и готовый вариант не наследуют номер строки другого бланка', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		const original = await request.get('/api/v1/document-templates/' + kind + '/file');
		expect(original.ok()).toBe(true);
		const n = await start(page, info);
		await props(page).getByRole('button', { name: 'Переместить „Клиент“' }).press('ArrowDown');
		await pair(page, n + 1);
		await pickFile(page, await original.body());
		await button(page, 'Сохранить').click();
		await expect(button(page, 'Сохранить')).toBeHidden();
		await loaded(page);
		await expect(selected(page)).toHaveCount(0);
		await button(page, 'Отменить').click();
		await pair(page, n + 1);
		await button(page, 'Готовые шаблоны').click();
		await page.getByRole('menuitem', { name: 'Прежний книжный бланк', exact: true }).click();
		await loaded(page);
		await expect(selected(page)).toHaveCount(0);
		await button(page, 'Отменить').click();
		await pair(page, n + 1);
	});
});

test.describe('the editor', () => {
	test.afterEach(({ request }, info) => restoreStandard(request, documentOf(info).kind));

	test('qr block picks a link from the list', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const link = `https://example.com/${uniq('qr')}`;
		const name = `Сайт ${uniq()}`;
		const before = (await (await request.get('/api/v1/settings')).json()) as {
			firm_links: { id: string; name: string; url: string; enabled: boolean }[];
		};
		try {
			const added = { id: `link_${Date.now().toString(36)}`, name, url: link, enabled: true };
			const patch = await request.patch('/api/v1/settings', {
				data: { firm_links: [...before.firm_links, added] }
			});
			expect(patch.ok()).toBe(true);
			await openEditor(page, info);
			await addBlock(page, 'QR-код');
			await expect(item(page, 'QR-код · Telegram')).toBeVisible();
			const preview = page.getByRole('region', { name: 'Превью' });
			await expect(preview.getByRole('img', { name: /^Страница 1 из \d+$/ })).toBeVisible({
				timeout: previewTimeout
			});
			await expect(page.getByText('Шаблон не построен')).toHaveCount(0);

			await props(page).getByRole('combobox', { name: 'Откуда ссылка' }).click();
			await page.getByRole('option', { name }).click();
			await expect(item(page, `QR-код · ${name}`)).toBeVisible();
			await expect(props(page).getByRole('textbox', { name: 'Ссылка' })).toHaveCount(0);
			await expect
				.poll(async () => JSON.stringify((await fetchTemplate(request, kind)).template))
				.toContain(`{ссылка.${added.id}}`);
			await expect(preview.getByRole('img', { name: /^Страница 1 из \d+$/ })).toBeVisible();

			await props(page).getByRole('combobox', { name: 'Откуда ссылка' }).click();
			await page.getByRole('option', { name: 'Своя ссылка' }).click();
			await expect(props(page).getByRole('textbox', { name: 'Ссылка' })).toHaveValue('https://');
		} finally {
			const restore = { firm_links: before.firm_links };
			expect((await request.patch('/api/v1/settings', { data: restore })).ok()).toBe(true);
		}
	});

	test('графический ключ добавляется только в выбранный шаблон и по умолчанию виден сервису', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		await openEditor(page, info);
		await expect(item(page, 'Графический ключ')).toHaveCount(0);
		await addBlock(page, 'Графический ключ');
		await expect(props(page)).toContainText('По рисунку можно разблокировать устройство');
		await expect(props(page).getByRole('combobox', { name: 'Экземпляры' })).toContainText(
			'Только в экземпляре сервиса'
		);
		await props(page).getByRole('textbox', { name: 'Сторона сетки, мм' }).fill('26');
		await expect
			.poll(async () =>
				allBlocks((await fetchTemplate(request, kind)).template).find(
					(b) => b.body.type === 'pattern'
				)
			)
			.toEqual({
				copies: 'service',
				body: { type: 'pattern', align: 'center', size_mm: 26 }
			});
		await page.reload();
		await openPanels(page);
		await expect(item(page, 'Графический ключ')).toBeVisible();
		await expect(
			page.getByRole('region', { name: 'Превью' }).getByRole('img', { name: /^Страница 1 из \d+$/ })
		).toBeVisible();
	});

	test('opens_from_documents_settings', async ({ page }, info) => {
		const { kind, name } = documentOf(info);
		await page.goto('/settings/documents');
		await page.getByRole('link', { name: `Изменить шаблон: ${name}`, exact: true }).click();
		await expect(page).toHaveURL(new RegExp(`/templates/${kind}$`));
		await expect(blocks(page)).toBeHidden();
		await openPanels(page);
		await expect(blocks(page).getByRole('button', { name: 'Страница', exact: true })).toBeVisible();
		// The standard act starts with its head: several blocks under «Страница», each can be dragged.
		const handles = blocks(page).getByRole('button', { name: /^Переместить / });
		await expect(handles.first()).toBeVisible();
		expect(await handles.count()).toBeGreaterThan(3);
		await expect(
			page.getByRole('region', { name: 'Превью' }).getByRole('img', { name: /^Страница 1 из \d+$/ })
		).toBeVisible();
		await expect(page.getByRole('combobox', { name: 'Документ' })).toContainText(name);
	});

	test('черновик листа сохраняется по галочке и отменяется одним шагом', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		const before = await fetchTemplate(request, kind);
		let writes = 0;
		page.on('request', (req) => {
			if (req.method() === 'PUT' && req.url().endsWith('/document-templates/' + kind)) writes++;
		});
		await openEditor(page, info);
		const signatures = blocks(page)
			.getByRole('button', { name: /^Подписи ·/ })
			.first();
		await signatures.click();
		const left = props(page).getByRole('textbox', { name: 'Слева', exact: true });
		const original = await left.inputValue();
		const begin = props(page).getByRole('button', { name: 'Править на листе' });
		const save = page.getByRole('main').getByRole('button', { name: 'Сохранить', exact: true });
		await begin.click();
		const own = uniq('Моя подпись');
		await left.fill(own);
		await expect(save).toBeEnabled();
		await page.getByRole('heading', { name: 'Редактор шаблонов' }).click();
		await page.keyboard.press('Escape');
		await expect(left).toHaveValue(original);
		await begin.click();
		await left.fill(own);
		await item(page, 'Страница').click();
		const dialog = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		await dialog.getByRole('button', { name: 'Остаться' }).click();
		await expect(left).toHaveValue(own);
		await expect(save).toBeEnabled();
		expect(writes).toBe(0);
		await save.click();
		await expect(begin).toBeVisible();
		expect(writes).toBe(1);
		expect((await fetchTemplate(request, kind)).version).toBe(before.version + 1);
		await page.getByRole('heading', { name: 'Редактор шаблонов' }).click();
		await page.keyboard.press('ControlOrMeta+z');
		await expect(left).toHaveValue(original);
		await expect
			.poll(async () => (await fetchTemplate(request, kind)).template)
			.toEqual(before.template);
		await expect(page.getByRole('button', { name: 'Отменить', exact: true })).toBeDisabled();
	});

	test('черновик листа защищён при смене шаблона, отмене и переходе к настройкам', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		const before = await fetchTemplate(request, kind);
		await openEditor(page, info);
		await blocks(page)
			.getByRole('button', { name: /^Подписи ·/ })
			.first()
			.click();
		const left = props(page).getByRole('textbox', { name: 'Слева', exact: true });
		const original = await left.inputValue();
		const begin = props(page).getByRole('button', { name: 'Править на листе' });
		const dialog = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		await begin.click();
		await left.fill(uniq('Подпись'));
		await page.getByRole('button', { name: 'Готовые шаблоны' }).click();
		await page.getByRole('menuitem', { name: 'Как в MyWork 2', exact: true }).click();
		await dialog.getByRole('button', { name: 'Остаться' }).click();
		await expect(left).not.toHaveValue(original);
		const back = page.getByRole('link', { name: 'Документы и реквизиты' }).first();
		await back.click();
		await dialog.getByRole('button', { name: 'Отменить правку' }).click();
		await expect(page).toHaveURL(/\/settings\/documents$/);
		expect((await fetchTemplate(request, kind)).version).toBe(before.version);
		await openEditor(page, info);
		await blocks(page)
			.getByRole('button', { name: /^Подписи ·/ })
			.first()
			.click();
		await begin.click();
		const mark = uniq('Подпись');
		await left.fill(mark);
		await back.click();
		await dialog.getByRole('button', { name: 'Сохранить', exact: true }).click();
		await expect(page).toHaveURL(/\/settings\/documents$/);
		const saved = await fetchTemplate(request, kind);
		expect(saved.version).toBe(before.version + 1);
		expect(
			allBlocks(saved.template).some((b) => b.body.type === 'signatures' && b.body.left === mark)
		).toBe(true);
	});

	test('черновик листа не подменяет правку другого рабочего места без сравнения', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		const before = await fetchTemplate(request, kind);
		await openEditor(page, info);
		await blocks(page)
			.getByRole('button', { name: /^Подписи ·/ })
			.first()
			.click();
		await props(page).getByRole('button', { name: 'Править на листе' }).click();
		const left = props(page).getByRole('textbox', { name: 'Слева', exact: true });
		const mark = uniq('Моя подпись');
		await left.fill(mark);
		const other = { ...before.template, font_size_pt: before.template.font_size_pt + 1 };
		const put = await request.put('/api/v1/document-templates/' + kind, {
			data: { template: other, version: before.version }
		});
		expect(put.ok()).toBe(true);
		const save = page.getByRole('main').getByRole('button', { name: 'Сохранить', exact: true });
		await save.click();
		await page.getByRole('button', { name: 'Сравнить версии' }).click();
		const dialog = page.getByRole('dialog', { name: 'Сравнить версии' });
		const previews = dialog.getByRole('img', { name: /^Страница 1 из/ });
		await expect(previews).toHaveCount(2, { timeout: previewTimeout });
		const heading = await dialog.getByRole('heading', { name: 'Сравнить версии' }).boundingBox();
		const current = await dialog
			.getByRole('heading', { name: /^Сохранено в мастерской/ })
			.boundingBox();
		expect(Math.abs(current!.x - heading!.x)).toBeLessThan(2);
		await expect(dialog.getByRole('button', { name: /Штрихкод|Подпись слева/ })).toHaveCount(0);
		const scales = dialog.getByRole('combobox', { name: 'Масштаб' });
		await expect(scales).toHaveCount(2);
		const theirs = await scales.first().innerText();
		await scales.last().click();
		await page.getByRole('option', { name: '150 %', exact: true }).click();
		await expect(scales.last()).toContainText('150 %');
		await expect(scales.first()).toHaveText(theirs);
		await dialog.getByRole('button', { name: 'Остаться' }).press('Escape');
		await expect(dialog).toBeHidden();
		await expect(left).toHaveValue(mark);
		await page.getByRole('button', { name: 'Сравнить версии' }).click();
		// После загрузки обеих страниц меняются высота диалога и положение его кнопок.
		await expect(previews).toHaveCount(2, { timeout: previewTimeout });
		await dialog.getByRole('button', { name: 'Оставить моё' }).click();
		await expect(dialog).toBeHidden();
		await expect(left).toHaveValue(mark);
		await expect(save).toBeEnabled();
		expect((await fetchTemplate(request, kind)).template).toEqual(other);
		await save.click();
		await expect(props(page).getByRole('button', { name: 'Править на листе' })).toBeVisible();
		const mine = await fetchTemplate(request, kind);
		expect(mine.version).toBe(before.version + 2);
		expect(
			allBlocks(mine.template).some((b) => b.body.type === 'signatures' && b.body.left === mark)
		).toBe(true);
		await page.getByRole('heading', { name: 'Редактор шаблонов' }).click();
		await page.keyboard.press('ControlOrMeta+z');
		await expect.poll(async () => (await fetchTemplate(request, kind)).template).toEqual(other);
	});

	test('после потери ответа возврат исходной подписи сверяется с мастерской', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		const path = '/api/v1/document-templates/' + kind;
		const before = await fetchTemplate(request, kind);
		await openEditor(page, info);
		await blocks(page)
			.getByRole('button', { name: /^Подписи ·/ })
			.first()
			.click();
		const left = props(page).getByRole('textbox', { name: 'Слева', exact: true });
		const original = await left.inputValue();
		await props(page).getByRole('button', { name: 'Править на листе' }).click();
		let lost = false;
		await page.route('**' + path, async (route) => {
			if (route.request().method() !== 'PUT' || lost) return route.continue();
			lost = true;
			const answer = await route.fetch();
			expect(answer.ok()).toBe(true);
			await route.abort('failed');
		});
		const mine = uniq('Моя подпись');
		await left.fill(mine);
		const save = page.getByRole('main').getByRole('button', { name: 'Сохранить', exact: true });
		await save.click();
		await expect
			.poll(async () => (await fetchTemplate(request, kind)).version)
			.toBe(before.version + 1);
		await expect(save).toBeEnabled();
		await expect(left).toHaveValue(mine);
		await left.fill(original);
		await save.click();
		const compare = page.getByRole('button', { name: 'Сравнить версии' });
		await expect(compare).toBeVisible();
		await expect(left).toHaveValue(original);
		expect((await fetchTemplate(request, kind)).version).toBe(before.version + 1);
		await compare.click();
		await page
			.getByRole('dialog', { name: 'Сравнить версии' })
			.getByRole('button', { name: 'Оставить моё' })
			.click();
		await save.click();
		await expect(save).toBeHidden();
		const restored = await fetchTemplate(request, kind);
		expect(restored.template).toEqual(before.template);
		expect(restored.version).toBe(before.version + 2);
	});

	for (const decision of ['Сохранить', 'Отменить правку']) {
		test(
			'после перестановки блоков удаление не затрагивает заголовок при «' + decision + '»',
			async ({ page, request }, info) => {
				const { kind } = documentOf(info);
				const initial = await fetchTemplate(request, kind);
				const text = allBlocks(initial.template).find((b) => b.body.type === 'text')?.body;
				if (text?.type !== 'text') throw new Error('В образце нет текстового блока');
				const row = (label: string): Block => ({ copies: 'both', body: { ...text, text: label } });
				const title = 'Заголовок';
				const mine = 'Мой заголовок';
				const fault = 'Неисправность';
				const first = { ...initial.template, blocks: [row(title), row(fault)] };
				const other = { ...first, blocks: [row(fault), row(title)] };
				async function change(template: Template, version: number) {
					const response = await request.put('/api/v1/document-templates/' + kind, {
						data: { template, version }
					});
					expect(response.ok()).toBe(true);
					return (await response.json()) as DocumentTemplate;
				}
				const before = await change(first, initial.version);
				await openEditor(page, info);
				await item(page, 'Текст · ' + title).click();
				await props(page).getByRole('button', { name: 'Править на листе' }).click();
				const field = props(page).getByRole('textbox', { name: 'Текст', exact: true });
				await field.fill(mine);
				const remote = await change(other, before.version);
				const save = page.getByRole('main').getByRole('button', { name: 'Сохранить', exact: true });
				await save.click();
				await page.getByRole('button', { name: 'Сравнить версии' }).click();
				await page
					.getByRole('dialog', { name: 'Сравнить версии' })
					.getByRole('button', { name: 'Оставить моё' })
					.click();
				await expect(save).toBeEnabled();
				await blocks(page)
					.getByRole('button', { name: 'Действия: Текст · ' + fault, exact: true })
					.click();
				await page.getByRole('menuitem', { name: 'Удалить', exact: true }).click();
				const question = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
				await question.getByRole('button', { name: decision, exact: true }).click();
				await expect(save).toBeHidden();
				if (decision === 'Сохранить') {
					await expect
						.poll(async () => (await fetchTemplate(request, kind)).version)
						.toBe(remote.version + 2);
					expect(textsOf((await fetchTemplate(request, kind)).template)).toEqual([mine]);
				} else {
					await expect(
						page.getByText('Список блоков изменился. Выберите действие ещё раз.').first()
					).toBeVisible();
					expect((await fetchTemplate(request, kind)).template).toEqual(other);
					await expect(item(page, 'Страница')).toHaveAttribute('aria-pressed', 'true');
				}
			}
		);
	}

	test('черновик листа блокирует неверное число, проверяет смену заказа и импорт', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		const client = uniq('Образцов');
		const order = await createOrder(request, { clientName: client });
		const before = await fetchTemplate(request, kind);
		await openEditor(page, info);
		await item(page, 'Штрихкод').first().click();
		await props(page).getByRole('button', { name: 'Править на листе' }).click();
		const height = props(page).getByRole('textbox', { name: 'Высота, мм', exact: true });
		const save = page.getByRole('main').getByRole('button', { name: 'Сохранить', exact: true });
		await height.fill('13');
		await expect(save).toBeEnabled();
		await height.fill('900');
		await expect(save).toBeDisabled();
		const field = page.getByRole('combobox', { name: 'Заказ для примера' });
		await field.fill(client);
		await page.getByRole('option', { name: new RegExp('№ ' + order.id + '\\b') }).click();
		const dialog = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		await expect(dialog.getByRole('button', { name: 'Сохранить', exact: true })).toBeDisabled();
		await dialog.getByRole('button', { name: 'Остаться' }).click();
		await expect(field).toHaveValue('Пример');
		await expect(height).toHaveValue('900');
		await height.fill('14');
		await expect(save).toBeEnabled();
		await page.getByRole('button', { name: 'Файл', exact: true }).click();
		await page.getByRole('menuitem', { name: 'Загрузить из файла…' }).click();
		await dialog.getByRole('button', { name: 'Остаться' }).click();
		await expect(height).toHaveValue('14');
		await height.press('Escape');
		await expect(props(page).getByRole('button', { name: 'Править на листе' })).toBeVisible();
		expect((await fetchTemplate(request, kind)).version).toBe(before.version);
	});

	test('старый сервер оставляет редактор блоков и просмотр без новых параметров', async ({
		page
	}, info) => {
		await page.route('**/api/v1/document-terms', (route) =>
			route.fulfill({ status: 404, json: { code: 'not_found', message: 'Нет маршрута' } })
		);
		const preview = page.waitForRequest(
			(req) => req.url().endsWith('/preview') && req.method() === 'POST'
		);
		await page.goto(`/templates/${documentOf(info).kind}`);
		await expect(page.getByRole('button', { name: 'Блоки', exact: true })).toHaveCount(0);
		await blocks(page)
			.getByRole('button', { name: /^Подписи ·/ })
			.first()
			.click();
		await expect(props(page).getByRole('textbox', { name: 'Слева', exact: true })).toBeVisible();
		await expect(props(page).getByRole('button', { name: 'Править на листе' })).toHaveCount(0);
		const body = (await preview).postDataJSON();
		expect(body).not.toHaveProperty('include_regions');
		expect(body).not.toHaveProperty('terms_draft');
	});

	test('adds_text_block_and_saves', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const mark = uniq('Строка');
		await openEditor(page, info);
		await addText(page, mark);
		await expect
			.poll(async () => textsOf((await fetchTemplate(request, kind)).template))
			.toContain(mark);
		expect((await fetchTemplate(request, kind)).custom).toBe(true);

		await page.reload();
		await openPanels(page);
		await expect(item(page, `Текст · ${mark}`)).toBeVisible();
	});

	test('leaving_right_after_typing_saves_the_template_first', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const mark = uniq('Строка');
		await openEditor(page, info);
		// A slow server: leaving must wait for the answer.
		await page.route(`**/api/v1/document-templates/${kind}`, async (route) => {
			if (route.request().method() === 'PUT') await new Promise((r) => setTimeout(r, 700));
			await route.continue();
		});
		await addText(page, mark);
		await page.getByRole('link', { name: 'Документы и реквизиты' }).first().click();
		await expect(page).toHaveURL(/\/settings\/documents$/);
		expect(textsOf((await fetchTemplate(request, kind)).template)).toContain(mark);
		// В отличие от обычного поля, ввод с листа сохраняется только по явному выбору.
		await page.goto('/templates/' + kind);
		const preview = page.getByRole('region', { name: 'Превью' });
		await preview
			.getByRole('button', { name: 'Текст · ' + mark + ' · Экземпляр клиента' })
			.press('Enter');
		const mine = uniq('Надпись');
		await preview.getByRole('textbox').fill(mine);
		const back = page.getByRole('link', { name: 'Документы и реквизиты' }).first();
		await back.click();
		const question = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		await question.getByRole('button', { name: 'Остаться' }).press('Escape');
		await expect(question).toBeHidden();
		await expect(preview.getByRole('textbox')).toHaveValue(mine);
		expect(textsOf((await fetchTemplate(request, kind)).template)).toContain(mark);
		await back.click();
		await question.getByRole('button', { name: 'Сохранить', exact: true }).click();
		await expect(page).toHaveURL(/\/settings\/documents$/);
		expect(textsOf((await fetchTemplate(request, kind)).template)).toContain(mine);
	});

	test('a_failed_save_keeps_the_user_in_the_editor', async ({ page }, info) => {
		const { kind } = documentOf(info);
		await openEditor(page, info);
		await page.route(`**/api/v1/document-templates/${kind}`, (route) =>
			route.request().method() === 'PUT' ? route.abort('internetdisconnected') : route.continue()
		);
		await addText(page, uniq('Строка'));
		await page.getByRole('link', { name: 'Документы и реквизиты' }).first().click();
		await expect(page.getByText(/Шаблон не сохранён/).first()).toBeVisible();
		await expect(page).toHaveURL(new RegExp(`/templates/${kind}$`));
	});

	test('undo_hotkey_undoes_template_edit', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const mark = uniq('Строка');
		await openEditor(page, info);
		await addText(page, mark);
		await expect
			.poll(async () => textsOf((await fetchTemplate(request, kind)).template))
			.toContain(mark);
		const added = item(page, `Текст · ${mark}`);
		await expect(added).toBeVisible();

		// Out of the field: the key is the editor's, not the field's own undo.
		await page.getByRole('heading', { name: 'Редактор шаблонов' }).click();
		await page.keyboard.press('ControlOrMeta+z');
		await expect(added).toHaveCount(0);
		await expect
			.poll(async () => textsOf((await fetchTemplate(request, kind)).template))
			.not.toContain(mark);

		await page.reload();
		await openPanels(page);
		await expect(blocks(page).getByRole('button', { name: 'Страница', exact: true })).toBeVisible();
		// The block itself stays: only the text typed into it is undone.
		await expect(item(page, 'Текст · Текст')).toBeVisible();
		await expect(added).toHaveCount(0);
	});

	test('готовые варианты заменяют стандартный бланк и отменяются', async ({ page }, info) => {
		// The title of the variant of this browser's document (`crates/mw-docs/src/presets.rs`); the row of
		// the list cuts a long text, so it is found by the start.
		const title = new RegExp(
			info.project.name === 'webkit'
				? '^Текст · Акт выдачи оборудования'
				: '^Текст · Акт приёма оборудования'
		);
		const heading = blocks(page).getByRole('button', { name: title });
		await openEditor(page, info);
		await item(page, 'Страница').click();
		const layout = props(page).getByRole('combobox', { name: 'Раскладка' });
		await expect(layout).toContainText('Два рядом на альбомном A4');
		const margins = async (side: string, bottom: string) => {
			for (const name of ['Сверху', 'Слева', 'Справа'])
				await expect(props(page).getByRole('textbox', { name, exact: true })).toHaveValue(side);
			await expect(props(page).getByRole('textbox', { name: 'Снизу', exact: true })).toHaveValue(
				bottom
			);
		};
		await margins('6', '0');
		const preview = page.getByRole('region', { name: 'Превью' });
		await expect(preview.getByRole('img', { name: /^Страница 1 из \d+$/ })).toBeVisible();
		const firstPreview = await preview
			.getByRole('img', { name: /^Страница 1 из \d+$/ })
			.getAttribute('src');

		await page.getByRole('button', { name: 'Готовые шаблоны' }).click();
		await page.getByRole('menuitem', { name: 'Как в MyWork 2', exact: true }).click();
		await expect(
			page.getByText(/Шаблон заменён: «Как в MyWork 2»\. Отменить — (Ctrl\+Z|⌘Z)/)
		).toBeVisible();
		await expect(layout).toContainText('Два рядом на альбомном A4');
		await margins('8', '8');
		await expect(heading).toBeVisible();
		await expect(preview.getByRole('img', { name: /^Страница 1 из \d+$/ })).not.toHaveAttribute(
			'src',
			firstPreview ?? ''
		);

		// Out of the field: the key is the editor's.
		await page.getByRole('heading', { name: 'Редактор шаблонов' }).click();
		await page.keyboard.press('ControlOrMeta+z');
		await expect(layout).toContainText('Два рядом на альбомном A4');
		await expect(heading).toHaveCount(0);
		await margins('6', '0');

		await page.getByRole('button', { name: 'Готовые шаблоны' }).click();
		await page.getByRole('menuitem', { name: 'Прежний книжный бланк', exact: true }).click();
		await expect(layout).toContainText('2 на лист A4');
		await margins('10', '10');
		await page.getByRole('heading', { name: 'Редактор шаблонов' }).click();
		await page.keyboard.press('ControlOrMeta+z');
		await expect(layout).toContainText('Два рядом на альбомном A4');
		await margins('6', '0');
	});

	test('edits_every_block_type', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const sign = uniq('Подпись');
		const row = uniq('Строка');
		await openEditor(page, info);
		const p = props(page);
		const number = (name: string) => p.getByRole('textbox', { name, exact: true });

		await addBlock(page, 'Поля');
		await p.getByRole('button', { name: 'Добавить строку' }).click();
		await p
			.getByRole('group', { name: 'Строка 2' })
			.getByRole('textbox', { name: 'Название' })
			.fill(row);
		const second = p.getByRole('group', { name: 'Строка 2' });
		// The insert button is named after its row, and every row has «Жирная».
		await expect(
			p.getByRole('button', { name: `Вставить поле: ${row}`, exact: true })
		).toBeVisible();
		await expect(
			p.getByRole('button', { name: 'Вставить поле: Название', exact: true })
		).toBeVisible();
		await expect(second.getByRole('switch', { name: 'Жирная' })).toBeVisible();
		await addBlock(page, 'Штрихкод');
		// WebKit видит поле ещё во время закрытия меню. Клик дождётся доступности поля.
		const height = number('Высота, мм');
		await height.click();
		await height.fill('20');
		await expect(height).toHaveValue('20');
		await addBlock(page, 'Подписи');
		await p.getByRole('textbox', { name: 'Справа', exact: true }).fill(sign);
		await addBlock(page, 'Отступ');
		await number('Отступ, мм').fill('8');
		await addBlock(page, 'Колонки');
		await choose(p.getByRole('radio', { name: '3', exact: true }));
		await number('Промежуток, мм').fill('9');
		await addBlock(page, 'Подпись экземпляра');
		await choose(p.getByRole('radio', { name: 'По центру' }));
		await addBlock(page, 'Разделитель');

		const check = (t: Template) => {
			const all = allBlocks(t);
			const of = <T extends Block['body']['type']>(type: T) =>
				all
					.map((b) => b.body)
					.filter((b): b is Extract<Block['body'], { type: T }> => b.type === type);
			// The standard act has some of these blocks too: the ones added are the last of their kind.
			expect(of('fields').at(-1)?.rows[1]?.label).toBe(row);
			expect(of('barcode').at(-1)?.height_mm).toBe(20);
			expect(of('signatures').at(-1)?.right).toBe(sign);
			expect(of('spacer').at(-1)?.mm).toBe(8);
			expect(of('columns').at(-1)?.columns.length).toBe(3);
			expect(of('columns').at(-1)?.gap_mm).toBe(9);
			expect(of('copy_label').at(-1)?.align).toBe('center');
			expect(of('separator').length).toBeGreaterThan(0);
		};
		await expect(async () => {
			check((await fetchTemplate(request, kind)).template);
		}).toPass({ timeout: 5000 });

		await page.reload();
		await openPanels(page);
		await item(page, 'Отступ · 8 мм').click();
		await expect(number('Отступ, мм')).toHaveValue('8');
		await item(page, 'Колонки · 3').click();
		await expect(number('Промежуток, мм')).toHaveValue('9');
		await expect(p.getByRole('radio', { name: '3', exact: true })).toBeChecked();
		await item(page, 'Штрихкод').last().click();
		await expect(number('Высота, мм')).toHaveValue('20');
	});

	test('insert_field_into_text', async ({ page }, info) => {
		await openEditor(page, info);
		await addText(page, 'abcd');
		const p = props(page);
		const field = p.getByRole('textbox', { name: 'Текст', exact: true });
		await field.evaluate((el: HTMLTextAreaElement) => {
			el.focus();
			el.setSelectionRange(2, 2);
		});
		await p.getByRole('button', { name: 'Вставить поле' }).click();
		await p.getByRole('combobox', { name: 'Поле' }).fill('номер');
		await page.getByRole('option', { name: 'Номер заказа' }).click();
		await expect(field).toHaveValue('ab{заказ.номер}cd');
		// The focus is back in the field, the caret right after what was put in.
		await expect(field).toBeFocused();
		expect(await field.evaluate((el: HTMLTextAreaElement) => el.selectionStart)).toBe(
			'ab{заказ.номер}'.length
		);
	});

	test('export_and_import_file', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const mark = uniq('Строка');
		await openEditor(page, info);
		const before = (await fetchTemplate(request, kind)).template;

		const saving = page.waitForEvent('download');
		await page.getByRole('button', { name: 'Файл' }).click();
		await page.getByRole('menuitem', { name: 'Сохранить в файл…' }).click();
		const download = await saving;
		expect(download.suggestedFilename()).toBe(
			kind === 'warranty_intake_act'
				? 'akt-priema-garantiya.mwtemplate'
				: 'akt-vydachi-garantiya.mwtemplate'
		);
		const path = await download.path();

		await addText(page, mark);
		await expect(item(page, `Текст · ${mark}`)).toBeVisible();
		await pickFile(page, path);
		const save = page.getByRole('button', { name: 'Сохранить', exact: true });
		await expect(save).toBeEnabled();
		await expect(item(page, `Текст · ${mark}`)).toHaveCount(0);
		expect(textsOf((await fetchTemplate(request, kind)).template)).toContain(mark);
		await save.click();
		await expect(save).toBeHidden();
		await expect
			.poll(async () => textsOf((await fetchTemplate(request, kind)).template))
			.toEqual(textsOf(before));

		// The load is a step of the history: undone, the block is back.
		await page.getByRole('heading', { name: 'Редактор шаблонов' }).click();
		await page.keyboard.press('ControlOrMeta+z');
		await expect(item(page, `Текст · ${mark}`)).toBeVisible();
	});

	for (const decision of ['Взять новое', 'Оставить моё']) {
		test(`совпадающий файл после изменения в мастерской — ${decision}`, async ({
			page,
			request
		}, info) => {
			const { kind } = documentOf(info);
			const path = '/api/v1/document-templates/' + kind;
			await openEditor(page, info);
			const before = await fetchTemplate(request, kind);
			const file = await request.get(path + '/file');
			expect(file.ok()).toBe(true);
			const other = { ...before.template, font_size_pt: before.template.font_size_pt + 1 };
			const saved = await request.put(path, { data: { template: other, version: before.version } });
			expect(saved.ok()).toBe(true);
			const versions: number[] = [];
			page.on('request', (req) => {
				if (req.method() === 'PUT' && req.url().endsWith(path))
					versions.push(req.postDataJSON().version);
			});
			await pickFile(page, await file.body());
			const save = page.getByRole('button', { name: 'Сохранить', exact: true });
			const undo = page.getByRole('button', { name: 'Отменить', exact: true });
			await expect(save).toBeEnabled();
			expect(versions).toEqual([]);
			await save.click();
			const compare = page.getByRole('button', { name: 'Сравнить версии' });
			await expect(compare).toBeVisible();
			expect(versions).toEqual([before.version]);
			await compare.click();
			const dialog = page.getByRole('dialog', { name: 'Сравнить версии' });
			await dialog.getByRole('button', { name: decision }).click();
			await expect(dialog).toBeHidden();
			expect((await fetchTemplate(request, kind)).template).toEqual(other);
			if (decision === 'Оставить моё') {
				await save.click();
				await expect(save).toBeHidden();
				expect((await fetchTemplate(request, kind)).template).toEqual(before.template);
				await undo.click();
				await expect.poll(async () => (await fetchTemplate(request, kind)).template).toEqual(other);
				expect(versions).toEqual([before.version, before.version + 1, before.version + 2]);
			} else {
				await expect(save).toBeHidden();
				expect(versions).toEqual([before.version]);
			}
			await expect(undo).toBeDisabled();
		});
	}

	test('файл с ошибкой Typst не заменяет исправный бланк', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const initial = await fetchTemplate(request, kind);
		const file: TemplateFile = {
			format: 'mwtemplate',
			format_version: 7,
			template: {
				...initial.template,
				blocks: [
					{ copies: 'both', body: { type: 'typst_code', code: 'Проба\n#unknown_type_name' } }
				]
			}
		};
		const puts: string[] = [];
		page.on('request', (r) => {
			if (r.method() === 'PUT') puts.push(r.url());
		});
		await openEditor(page, info);
		await pickFile(page, Buffer.from(JSON.stringify(file)));
		const failure = page.getByRole('region', { name: 'Превью' }).getByRole('alert');
		await expect(failure).toContainText('Typst-код · Проба · строка 2');
		expect(puts).toEqual([]);
		await expect(page.getByRole('button', { name: 'Сохранить', exact: true })).toBeDisabled();
		await page.keyboard.press('Escape');
		await expect(failure).toHaveCount(0);
		await expect(page.getByRole('button', { name: 'Отменить', exact: true })).toBeDisabled();
		expect(await fetchTemplate(request, kind)).toEqual(initial);
	});

	test('bad_file_leaves_editor_unchanged', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const original = await fetchTemplate(request, kind);
		const file = { format: 'mwtemplate', format_version: 7, template: original.template };
		const content = Buffer.from(JSON.stringify(file));
		const padded = (bytes: number) =>
			Buffer.concat([content, Buffer.alloc(bytes - content.length, 32)]);
		const posts: string[] = [];
		page.on('request', (req) => {
			if (req.method() === 'POST' && req.url().endsWith('/file')) posts.push(req.url());
		});
		await openEditor(page, info);
		const handles = blocks(page).getByRole('button', { name: /^Переместить / });
		const count = await handles.count();
		await pickFile(page, Buffer.from('{"format":"x"}'));
		await expect(page.getByText('Это не файл шаблона MyWork')).toBeVisible();
		await pickFile(page, Buffer.from(JSON.stringify({ ...file, format_version: 8 })));
		await expect(page.getByText('Файл сделан в более новой версии программы')).toBeVisible();
		await pickFile(page, padded(1_048_577));
		await expect(page.getByText(/превышает 1 МиБ/)).toBeVisible();
		expect(posts).toHaveLength(2);
		await expect(handles).toHaveCount(count);
		const save = page.getByRole('button', { name: 'Сохранить', exact: true });
		await expect(save).toBeHidden();
		await pickFile(page, padded(1_048_576));
		await expect(save).toBeEnabled();
		expect(posts).toHaveLength(3);
		await page.keyboard.press('Escape');
		await expect(save).toBeHidden();
		await expect(page.getByRole('button', { name: 'Отменить', exact: true })).toBeDisabled();
		expect(await fetchTemplate(request, kind)).toEqual(original);
	});

	test('block_menu_actions', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const a = uniq('Один');
		const b = uniq('Два');
		await openEditor(page, info);
		await addText(page, a);
		await addText(page, b);
		await expect(item(page, `Текст · ${b}`)).toBeVisible();
		const menu = async (label: string, action: string | RegExp) => {
			await blocks(page)
				.getByRole('button', { name: `Действия: ${label}` })
				.first()
				.click();
			await page
				.getByRole(
					'menuitem',
					typeof action === 'string' ? { name: action, exact: true } : { name: action }
				)
				.last()
				.click();
		};
		const texts = async () => textsOf((await fetchTemplate(request, kind)).template);

		// «Дублировать»: a copy right after, and it is the one chosen.
		await menu(`Текст · ${a}`, 'Дублировать');
		await expect(item(page, `Текст · ${a}`)).toHaveCount(2);
		await expect.poll(async () => (await texts()).filter((t) => t === a).length).toBe(2);

		// «В колонку 1»: into the first column of a new columns block, and «Вынести из колонок» back.
		await addBlock(page, 'Колонки');
		// The standard act has columns of its own: the menu names the block, and the new one is the last.
		await menu(`Текст · ${b}`, /^В колонку 1 блока \d+$/);
		await expect
			.poll(async () => {
				const t = (await fetchTemplate(request, kind)).template;
				const cols = t.blocks.findLast((x) => x.body.type === 'columns')?.body;
				return cols?.type === 'columns' ? textsOf({ ...t, blocks: cols.columns[0] ?? [] }) : [];
			})
			.toEqual([b]);
		await menu(`Текст · ${b}`, 'Вынести из колонок');
		await expect
			.poll(async () => {
				const t = (await fetchTemplate(request, kind)).template;
				const cols = t.blocks.findLast((x) => x.body.type === 'columns')?.body;
				return cols?.type === 'columns' ? cols.columns.flat().length : -1;
			})
			.toBe(0);

		// «Удалить»: both copies of the first text go one by one.
		await menu(`Текст · ${a}`, 'Удалить');
		await expect(item(page, `Текст · ${a}`)).toHaveCount(1);
		await menu(`Текст · ${a}`, 'Удалить');
		await expect(item(page, `Текст · ${a}`)).toHaveCount(0);
		await expect.poll(async () => (await texts()).includes(a)).toBe(false);
		expect(await texts()).toContain(b);
	});

	test('sample_order_search', async ({ page, request }, info) => {
		const client = uniq('Образцов');
		const order = await createOrder(request, { clientName: client });
		await openEditor(page, info);
		const preview = page.getByRole('region', { name: 'Превью' });
		await expect(preview.getByRole('img', { name: /^Страница 1 из \d+$/ })).toBeVisible();
		const field = page.getByRole('combobox', { name: 'Заказ для примера' });
		const rendered = page.waitForRequest(
			(r) => r.url().includes('/preview') && (r.postData() ?? '').includes(`"order_id":${order.id}`)
		);
		await field.fill(client);
		await page.getByRole('option', { name: new RegExp(`№ ${order.id}\\b`) }).click();
		await rendered;
		await expect(field).toHaveValue(new RegExp(`№ ${order.id}\\b`));
		await expect(preview.getByRole('img', { name: /^Страница 1 из \d+$/ })).toBeVisible();

		// «Пример» again: the sample order, the orders found are not offered any more.
		await field.fill('Пр');
		await page.getByRole('option', { name: 'Пример' }).click();
		await expect(field).toHaveValue('Пример');
	});

	test('sidebar_keeps_settings_current', async ({ page }, info) => {
		await openEditor(page, info);
		await expect(
			page.getByRole('navigation').getByRole('link', { name: 'Настройки' })
		).toHaveAttribute('aria-current', 'page');
	});

	test('reset_to_standard', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const mark = uniq('Строка');
		await openEditor(page, info);
		const reset = page.getByRole('button', { name: 'Сбросить к стандартному' });
		await addText(page, mark);
		await expect(reset).toBeEnabled();
		await expect.poll(async () => (await fetchTemplate(request, kind)).custom).toBe(true);

		await reset.click();
		await expect(reset).toBeDisabled();
		await expect(item(page, `Текст · ${mark}`)).toHaveCount(0);
		await expect.poll(async () => (await fetchTemplate(request, kind)).custom).toBe(false);
	});
});

// Own Typst code (plan 7.3): the «Typst-код» block is built by the render process of the server; its
// errors are shown at their lines over the preview and under the code, and code that runs too long is
// stopped in five seconds.
test.describe('own Typst code', () => {
	test.afterEach(({ request }, info) => restoreStandard(request, documentOf(info).kind));

	/** The code of a new «Typst-код» block. */
	const DEFAULT_CODE =
		'// Свой Typst-код: v("ключ") — значение поля, copy — экземпляр\n#v("order.number")\n';
	/** Code that never ends in time (the one of the render process's own tests). */
	const ENDLESS = '#for i in range(100000) { for j in range(100000) {} }';

	const preview = (page: Page) => page.getByRole('region', { name: 'Превью' });
	const failure = (page: Page) => preview(page).getByRole('alert');
	const pageImage = (page: Page) => preview(page).getByRole('img', { name: /^Страница 1 из \d+$/ });
	const code = (page: Page) => props(page).getByRole('textbox', { name: 'Typst-код', exact: true });
	/** The answer to a preview of a model with own code in it. */
	const codePreview = (page: Page) =>
		page.waitForResponse(
			(r) => r.url().includes('/preview') && (r.request().postData() ?? '').includes('"typst_code"')
		);

	test('длинная диагностика прокручивается, предыдущий лист остаётся виден до исправления', async ({
		page
	}, info) => {
		await openEditor(page, info);
		const ready = codePreview(page);
		await addBlock(page, 'Typst-код');
		expect((await ready).status()).toBe(200);
		const figure = preview(page).getByRole('figure').first();
		await expect(figure.getByRole('button').first()).toBeVisible();
		const image = pageImage(page).first();
		const original = await image.getAttribute('src');
		const response = codePreview(page);
		await code(page).fill(Array(20).fill('#let broken = ').join('\n'));
		expect((await response).status()).toBe(422);
		const messages = failure(page).getByRole('listitem');
		await expect(messages).toHaveCount(20);
		await expect(image).toHaveAttribute('src', original!);
		await expect(figure.getByRole('button')).toHaveCount(0);
		await expect(image).toBeInViewport({ ratio: 0.25, timeout: 2000 });
		await messages.last().scrollIntoViewIfNeeded();
		await expect(messages.last()).toBeInViewport();
		await expect(messages.first()).not.toBeInViewport();
		await expect(image).toBeInViewport({ ratio: 0.25 });
		await code(page).fill(DEFAULT_CODE);
		await expect(failure(page)).toHaveCount(0);
		await expect(figure.getByRole('button').first()).toBeVisible();
		await expect(image).not.toHaveAttribute('src', original!);
	});
	test('a Typst code block previews and shows its error at the line', async ({ page }, info) => {
		await openEditor(page, info);
		const drawn = codePreview(page);
		await addBlock(page, 'Typst-код');
		await expect(code(page)).toHaveValue(DEFAULT_CODE);
		expect((await drawn).status()).toBe(200);
		await expect(pageImage(page)).toBeVisible();
		await expect(failure(page)).toHaveCount(0);

		await code(page).fill('x\n#nope');
		await expect(failure(page)).toContainText('Шаблон не построен');
		await expect(failure(page)).toContainText('Typst-код · x · строка 2, знак 2: ');
		await expect(props(page).getByText(/^Строка 2, знак 2: /)).toBeVisible();
		await expect(code(page)).toHaveAttribute('aria-invalid', 'true');

		await code(page).fill('#v("order.number")');
		await expect(failure(page)).toHaveCount(0);
		await expect(props(page).getByText(/^Строка \d+, знак \d+: /)).toHaveCount(0);
		await expect(code(page)).not.toHaveAttribute('aria-invalid', 'true');
		await expect(pageImage(page)).toBeVisible();
	});

	for (const selected of ['Страница', 'Текст']) {
		test(`отмена преобразования в Typst-код возвращает выбор «${selected}»`, async ({
			page
		}, info) => {
			await openEditor(page, info);
			const menu = blocks(page).getByRole('button', {
				name: /^Действия: Текст · Акт /
			});
			const label = (await menu.getAttribute('aria-label'))!.replace(/^Действия: /, '');
			if (selected === 'Текст') await item(page, label).click();
			const previous = item(page, selected === 'Текст' ? label : selected);
			await expect(previous).toHaveAttribute('aria-pressed', 'true');
			await menu.click();
			await page.getByRole('menuitem', { name: 'Свой Typst-код', exact: true }).click();
			await expect(
				props(page).getByRole('heading', { name: 'Typst-код', exact: true })
			).toBeVisible();
			await expect(code(page)).toHaveValue(/v\("/);
			await expect(item(page, label)).toHaveCount(0);

			// Out of the field: the key is the editor's, not the field's own undo.
			await page.getByRole('heading', { name: 'Редактор шаблонов' }).click();
			await page.keyboard.press('ControlOrMeta+z');
			await expect(props(page).getByRole('heading', { name: selected, exact: true })).toBeVisible();
			await expect(item(page, label)).toBeVisible();
			await expect(previous).toHaveAttribute('aria-pressed', 'true');
		});
	}

	test('badges insert code at the caret', async ({ page }, info) => {
		await openEditor(page, info);
		await addBlock(page, 'Typst-код');
		await code(page).fill('#{ ');
		await props(page).getByRole('button', { name: 'Вставить: Отступ' }).click();
		await expect(code(page)).toHaveValue('#{ vspace(5mm)');
		await expect(code(page)).toBeFocused();

		// The tooltip is opened by the pointer coming to the badge; a preview that redraws the panel at
		// that moment closes it, so the pointer comes again.
		const chip = props(page).getByRole('button', { name: 'Вставить: Номер заказа' });
		await expect(async () => {
			await page.mouse.move(0, 0);
			await chip.hover();
			await expect(page.getByRole('tooltip')).toHaveText('#v("order.number")', { timeout: 1500 });
		}).toPass();
	});

	test('endless code stops in five seconds', async ({ page }, info) => {
		test.setTimeout(60_000);
		await openEditor(page, info);
		await addBlock(page, 'Typst-код');
		await code(page).fill(ENDLESS);
		await expect(failure(page)).toContainText('дольше 5 секунд', { timeout: 20_000 });

		// The stopped process is replaced: the next code is built.
		await code(page).fill('#v("order.number")');
		await expect(failure(page)).toHaveCount(0, { timeout: 20_000 });
		await expect(pageImage(page)).toBeVisible();
	});

	test('saved code failure warns about the standard template in the editor', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		await openEditor(page, info);
		await addBlock(page, 'Typst-код');
		await code(page).fill('#nope');
		await expect
			.poll(async () => allBlocks((await fetchTemplate(request, kind)).template))
			.toContainEqual(expect.objectContaining({ body: { type: 'typst_code', code: '#nope' } }));
		const file = await request.get(`/api/v1/documents/${kind}?format=png`);
		expect(file.ok()).toBe(true);
		expect((await file.json()).standard_fallback).toBe(true);
		await page.reload();
		await expect(page.getByText(/При печати использован стандартный шаблон/)).toBeVisible();
		await page.getByRole('button', { name: 'Открыть блок с ошибкой' }).click();
		await expect(code(page)).toHaveValue('#nope');
		await code(page).fill('Исправлено');
		await expect(page.getByText(/При печати использован стандартный шаблон/)).toHaveCount(0);
	});

	test('the code block is saved', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const mark = uniq('Код');
		const typed = `// Своя строка\n#text[${mark}]\n`;
		await openEditor(page, info);
		await addBlock(page, 'Typst-код');
		await code(page).fill(typed);
		await expect
			.poll(async () => allBlocks((await fetchTemplate(request, kind)).template))
			.toContainEqual(expect.objectContaining({ body: { type: 'typst_code', code: typed } }));

		await page.reload();
		await openPanels(page);
		await item(page, `Typst-код · #text[${mark}]`).click();
		await expect(code(page)).toHaveValue(typed);
	});
});

// The server with an administrator (4174): a role without «settings_manage» and a user in it.
test.describe('without the right', () => {
	const ORIGIN = 'http://127.0.0.1:4174';
	test.use({ baseURL: ORIGIN });

	/** Test password of the user made here (fictional). */
	const CLERK_PASSWORD = 'e2e-templates-password';

	async function ok<T>(response: Awaited<ReturnType<APIRequestContext['post']>>): Promise<T> {
		if (!response.ok()) {
			throw new Error(`${response.status()} ${response.url()}: ${await response.text()}`);
		}
		return (await response.json()) as T;
	}

	async function makeClerk(playwright: PlaywrightWorkerArgs['playwright']['request']) {
		const anonymous = await playwright.newContext({ baseURL: ORIGIN });
		const { token } = await ok<LoginResponse>(
			await anonymous.post('/api/v1/auth/login', {
				data: { login: E2E_ADMIN_LOGIN, password: E2E_ADMIN_PASSWORD, device_label: '' }
			})
		);
		await anonymous.dispose();
		const admin = await playwright.newContext({
			baseURL: ORIGIN,
			extraHTTPHeaders: { Authorization: `Bearer ${token}` }
		});
		try {
			const role = await ok<Role>(
				await admin.post('/api/v1/roles', {
					data: { name: uniq('Приёмщик'), permissions: ['orders_create', 'orders_edit'] }
				})
			);
			const login = uniq('clerk');
			await ok<User>(
				await admin.post('/api/v1/users', {
					data: {
						login,
						display_name: 'Приёмщик',
						role_id: role.id,
						password: CLERK_PASSWORD,
						can_sign_in: true,
						is_master: false
					}
				})
			);
			return login;
		} finally {
			await admin.dispose();
		}
	}

	test('no_editor_without_permission', async ({ page, playwright }, info) => {
		const { kind, name } = documentOf(info);
		const login = await makeClerk(playwright.request);
		await signIn(page, login, CLERK_PASSWORD);

		await page.goto('/settings/documents');
		await expect(page.getByRole('button', { name: `Образец: ${name}`, exact: true })).toBeVisible();
		await expect(page.getByRole('link', { name: /^Изменить шаблон: / })).toHaveCount(0);

		await page.goto(`/templates/${kind}`);
		await expect(
			page.getByText('Изменять шаблоны может пользователь с правом «Настройки»')
		).toBeVisible();
		await expect(page.getByRole('region', { name: 'Блоки' })).toHaveCount(0);
		await expect(page.getByRole('button', { name: 'Сбросить к стандартному' })).toHaveCount(0);
	});
});

test('масштаб листа и выбор обеих копий сохраняют привязку к изображению без запроса и записи', async ({
	page
}, info) => {
	const { kind } = documentOf(info);
	let previews = 0;
	let writes = 0;
	page.on('request', (req) => {
		if (req.url().endsWith('/preview') && req.method() === 'POST') previews++;
		if (req.method() === 'PUT') writes++;
	});
	await page.goto(`/templates/${kind}`);
	const preview = page.getByRole('region', { name: 'Превью' });
	const image = preview.getByRole('img', { name: /^Страница 1 из/ });
	await expect(image).toBeVisible();
	await expect(blocks(page)).toBeHidden();
	await expect(props(page)).toBeHidden();
	const width = (await image.boundingBox())!.width;
	expect(width).toBeGreaterThan(920);
	const documentBox = await page.getByRole('combobox', { name: 'Документ' }).boundingBox();
	const reset = await page.getByRole('button', { name: 'Сбросить к стандартному' }).boundingBox();
	expect(Math.abs(documentBox!.y - reset!.y)).toBeLessThan(2);
	const source = await image.getAttribute('src');
	const service = preview.getByRole('button', { name: /Штрихкод.*сервиса/ });
	const client = preview.getByRole('button', { name: /Штрихкод.*клиента/ });
	const zoom = preview.getByRole('combobox', { name: 'Масштаб' });
	const part = async (target: Locator) => {
		const png = (await image.boundingBox())!;
		const r = (await target.boundingBox())!;
		return [
			(r.x - png.x) / png.width,
			(r.y - png.y) / png.height,
			r.width / png.width,
			r.height / png.height
		];
	};
	await client.click();
	await expect(service).toHaveAttribute('aria-pressed', 'true');
	await expect(client).toHaveAttribute('aria-pressed', 'true');
	await expect(preview.getByRole('figure').getByRole('button', { pressed: true })).toHaveCount(2);
	const initial = await part(client);
	for (const factor of [75, 100, 150]) {
		await zoom.click();
		await page.getByRole('option', { name: factor + ' %', exact: true }).click();
		await expect(zoom).toContainText(factor + ' %');
		expect(
			Math.abs((await image.boundingBox())!.width - (((297 * 96) / 25.4) * factor) / 100)
		).toBeLessThan(1);
		await client.scrollIntoViewIfNeeded();
		const actual = await part(client);
		for (const [i, fraction] of initial.entries()) expect(actual[i]).toBeCloseTo(fraction, 3);
		await expect(client).toHaveAttribute('aria-pressed', 'true');
	}
	const bottom = preview.getByRole('button', { name: /Подпись справа.*клиента/ }).last();
	await bottom.focus();
	await bottom.press('Space');
	await expect(bottom).toBeFocused();
	await expect(bottom).toHaveAttribute('aria-pressed', 'true');
	await expect(bottom).toBeInViewport();
	await service.click();
	await expect(service).toBeInViewport();
	await expect(bottom).toHaveAttribute('aria-pressed', 'false');
	await preview.getByRole('button', { name: 'Вписать' }).click();
	expect(Math.abs((await image.boundingBox())!.width - width)).toBeLessThan(1);
	await page.getByRole('button', { name: 'Свойства', exact: true }).click();
	await expect(props(page).getByRole('heading', { name: 'Штрихкод' })).toBeVisible();
	await page.getByRole('button', { name: 'Блоки', exact: true }).click();
	await expect(item(page, 'Штрихкод')).toBeVisible();
	await expect(service).toHaveAttribute('aria-pressed', 'true');
	await page.getByRole('button', { name: 'Свойства', exact: true }).click();
	await page.getByRole('button', { name: 'Блоки', exact: true }).click();
	await expect(props(page)).toBeHidden();
	await expect(blocks(page)).toBeHidden();
	await expect(image).toHaveAttribute('src', source!);
	await page.waitForTimeout(500);
	expect(previews).toBe(1);
	expect(writes).toBe(0);
});

test('узкий экран показывает лист первым, панели и мелкие подписи доступны при увеличении', async ({
	page
}, info) => {
	await page.setViewportSize({ width: 320, height: 585 });
	await page.goto(`/templates/${documentOf(info).kind}`);
	const preview = page.getByRole('region', { name: 'Превью' });
	const segments = page.getByRole('radiogroup', { name: 'Часть редактора' });
	await expect(segments.getByRole('radio', { name: 'Превью' })).toBeChecked();
	const image = preview.getByRole('img').first();
	await expect(image).toBeVisible();
	expect((await image.boundingBox())!.y).toBeLessThan(368);
	await preview.getByRole('combobox', { name: 'Масштаб' }).click();
	await page.getByRole('option', { name: '150 %', exact: true }).click();
	const right = preview.getByRole('button', { name: /Подпись справа.*клиента/ }).last();
	await right.click();
	await expect(right).toHaveAttribute('aria-pressed', 'true');
	await expect(right).toBeInViewport();
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
	await segments.getByRole('radio', { name: 'Свойства' }).check({ force: true });
	await expect(props(page).getByRole('textbox', { name: 'Справа', exact: true })).toBeVisible();
	await segments.getByRole('radio', { name: 'Блоки' }).check({ force: true });
	await expect(item(page, 'Страница')).toBeVisible();
	await segments.getByRole('radio', { name: 'Превью' }).check({ force: true });
	await expect(right).toHaveAttribute('aria-pressed', 'true');
	await preview.getByRole('button', { name: /Штрихкод.*сервиса/ }).click();
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
});

test.describe('сенсорный экран редактора', () => {
	test.use({ hasTouch: true, isMobile: true, deviceScaleFactor: 2 });

	test('масштаб листа целиком виден рядом со стрелками на 320 пикселях', async ({ page }) => {
		await page.setViewportSize({ width: 320, height: 585 });
		await page.goto('/templates/issue_act');
		const preview = page.getByRole('region', { name: 'Превью' });
		const zoom = preview.getByRole('combobox', { name: 'Масштаб' });
		const fit = preview.getByRole('button', { name: 'Вписать' });
		await expect(preview.getByRole('img').first()).toBeVisible({ timeout: previewTimeout });
		for (const size of ['125 %', '300 %']) {
			await zoom.tap();
			await page.getByRole('option', { name: size, exact: true }).tap();
			const text = zoom.getByText(size, { exact: true });
			await expect(text).toBeVisible();
			expect(await text.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
			expect(Math.abs((await zoom.boundingBox())!.y - (await fit.boundingBox())!.y)).toBeLessThan(
				2
			);
			expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
				320
			);
		}
	});

	test('перемещение на листе пальцем доступно по всей выбранной таблице', async ({ page }) => {
		await page.setViewportSize({ width: 390, height: 844 });
		await page.goto('/templates/issue_act');
		const preview = page.getByRole('region', { name: 'Превью' });
		const value = preview.getByRole('button', {
			name: /Значение · Строка 9 · Выполненные работы.*клиента/
		});
		const first = preview.getByRole('button', {
			name: /Значение · Строка 1 · Дата выдачи.*сервиса/
		});
		await expect(value).toBeVisible();
		await preview.getByRole('combobox', { name: 'Масштаб' }).tap();
		await page.getByRole('option', { name: '125 %', exact: true }).tap();
		await value.tap();
		await expect(value).toHaveCSS('touch-action', 'none');
		await expect(first).toHaveCSS('touch-action', 'auto');
		await preview.getByRole('button', { name: 'Вся таблица', exact: true }).tap();
		await expect(first).toHaveCSS('touch-action', 'none');
		await expect(value).toHaveCSS('touch-action', 'none');
		await expect(preview.getByRole('button', { name: /Штрихкод.*клиента/ })).toHaveCSS(
			'touch-action',
			'auto'
		);
		await preview.getByRole('button', { name: 'Сдвинуть вниз', exact: true }).tap();
		await expect(page.getByRole('button', { name: 'Сохранить', exact: true })).toBeEnabled();
		await page.keyboard.press('Escape');
	});
	test('команды помещаются в строку на планшете и телефоне', async ({ page }) => {
		await page.goto('/templates/warranty_issue_act');
		const image = page.getByRole('region', { name: 'Превью' }).getByRole('img').first();
		await expect(image).toBeVisible();
		const field = page.getByRole('combobox', { name: 'Документ' });
		const title = field.getByText('Акт выдачи после гарантии', { exact: true });
		const reset = page.getByRole('button', { name: 'Сбросить к стандартному' });
		const file = page.getByRole('button', { name: 'Файл', exact: true });
		const margins = page.getByRole('button', { name: 'Отступы', exact: true });
		const overflow = () => title.evaluate((el) => el.scrollWidth - el.clientWidth);
		const rowOffset = async (control: Locator) => {
			const [box, anchor] = await Promise.all([control.boundingBox(), reset.boundingBox()]);
			return box && anchor ? Math.abs(box.y - anchor.y) : Infinity;
		};
		for (const width of [1280, 1440, 1080, 1024, 900, 768, 600, 320]) {
			await page.setViewportSize({ width, height: width === 320 ? 585 : 820 });
			// Переход на значки заменяет кнопки в кадре после resize.
			await page.evaluate(
				() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
			);
			if (width >= 900) {
				await expect.poll(() => rowOffset(field), { message: String(width) }).toBeLessThan(2);
			} else {
				await expect(page.getByRole('radiogroup', { name: 'Часть редактора' })).toBeVisible();
			}
			await expect.poll(() => rowOffset(file), { message: String(width) }).toBeLessThan(2);
			await expect.poll(() => rowOffset(margins), { message: String(width) }).toBeLessThan(2);
			await expect.poll(overflow).toBeLessThanOrEqual(1);
		}
		await expect.poll(async () => (await image.boundingBox())?.width ?? Infinity).toBeLessThan(320);
		await expect.poll(async () => (await image.boundingBox())?.y ?? Infinity).toBeLessThan(450);
		await file.tap();
		await expect(page.getByRole('menuitem', { name: 'Загрузить из файла…' })).toBeVisible();
		await page.keyboard.press('Escape');
		await page.getByRole('button', { name: 'Готовые шаблоны' }).tap();
		await expect(page.getByRole('menuitem', { name: 'Как в MyWork 2' })).toBeVisible();
	});
	test('на телефоне при ошибке остаётся черновик, а выбор другой части требует решения', async ({
		page
	}, info) => {
		await page.setViewportSize({ width: 320, height: 585 });
		const writes: string[] = [];
		page.on('request', (req) => {
			if (req.method() === 'PUT') writes.push(req.url());
		});
		await page.goto('/templates/' + documentOf(info).kind);
		const preview = page.getByRole('region', { name: 'Превью' });
		await preview.getByRole('combobox', { name: 'Масштаб' }).click();
		await page.getByRole('option', { name: '150 %', exact: true }).click();
		const signature = preview.getByRole('button', { name: /Подпись слева.*клиента/ }).last();
		await signature.tap();
		await preview.getByRole('button', { name: 'Править на листе' }).click();
		const save = page.getByRole('main').getByRole('button', { name: 'Сохранить', exact: true });
		await expect(save).toBeEnabled();
		await page.route('**/preview', (route) => route.abort('failed'), { times: 1 });
		await props(page).getByRole('textbox', { name: 'Слева', exact: true }).fill(uniq('Проба'));
		await page
			.getByRole('radiogroup', { name: 'Часть редактора' })
			.getByRole('radio', { name: 'Превью' })
			.click({ force: true });
		const retry = preview.getByRole('button', { name: 'Повторить', exact: true });
		await expect(retry).toBeVisible();
		await expect(preview.getByRole('img').first()).toBeVisible();
		await expect(signature).toHaveCount(0);
		await expect(save).toBeDisabled();
		expect(
			await page.getByRole('main').evaluate((el) => el.scrollWidth - el.clientWidth)
		).toBeLessThanOrEqual(1);
		await retry.tap();
		await expect(save).toBeEnabled();
		await expect(signature).toHaveAttribute('aria-pressed', 'true');
		const barcode = preview.getByRole('button', { name: /Штрихкод.*сервиса/ });
		await barcode.tap();
		const choice = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		await choice.getByRole('button', { name: 'Остаться' }).click();
		await expect(signature).toHaveAttribute('aria-pressed', 'true');
		await barcode.tap();
		await choice.getByRole('button', { name: 'Отменить правку' }).click();
		await expect(save).toBeHidden();
		await expect(barcode).toHaveAttribute('aria-pressed', 'true');
		expect(writes).toEqual([]);
	});
});

test.describe('перемещение на листе', () => {
	const kind = 'issue_act';
	const figure = (page: Page) => page.getByRole('region', { name: 'Превью' }).getByRole('figure');
	const save = (page: Page) => page.getByRole('button', { name: 'Сохранить', exact: true });
	const shown = (page: Page, name: RegExp) => figure(page).getByRole('button', { name });
	const shifted = (page: Page) => figure(page).getByRole('button', { pressed: true });
	const barcode = (page: Page) => shown(page, /Штрихкод.*клиента/);
	async function start(page: Page) {
		const writes: Template[] = [];
		page.on('request', (req) => {
			if (req.method() === 'PUT' && req.url().endsWith('/document-templates/' + kind)) {
				writes.push((req.postDataJSON() as { template: Template }).template);
			}
		});
		await page.goto('/templates/' + kind);
		await expect(barcode(page)).toBeVisible({ timeout: previewTimeout });
		return writes;
	}
	async function position(target: Locator) {
		await expect(target).toBeVisible();
		return target.evaluate((button) => {
			const rect = button.getBoundingClientRect();
			const png = button.closest('figure')!.querySelector('img')!.getBoundingClientRect();
			return {
				x: ((rect.left - png.left) * 297) / png.width,
				y: ((rect.top - png.top) * 210) / png.height
			};
		});
	}
	async function drag(page: Page, from: Locator, dx: number, dy: number) {
		await from.scrollIntoViewIfNeeded();
		const box = (await from.boundingBox())!;
		const image = (await figure(page).first().getByRole('img').boundingBox())!;
		const x = box.x + box.width / 2,
			y = box.y + box.height / 2;
		await page.mouse.move(x, y);
		await page.mouse.down();
		await page.mouse.move(x + (dx * image.width) / 297, y + (dy * image.height) / 210, {
			steps: 5
		});
	}
	test.afterEach(({ request }) => restoreStandard(request, kind));
	test('отмена перемещения не меняет печать', async ({ page, request }) => {
		const writes = await start(page);
		const code = barcode(page);
		const saveButton = save(page);
		await code.click();
		await page.keyboard.press('Shift+ArrowLeft');
		await expect(saveButton).toBeEnabled();
		await saveButton.click();
		await expect(saveButton).toBeHidden();
		const confirmed = await fetchTemplate(request, kind);
		const saved = await position(code);
		const render = async (format: 'png' | 'pdf') => {
			const response = await request.get('/api/v1/documents/' + kind + '?format=' + format);
			await expect(response).toBeOK();
			return response.body();
		};
		const before = await render('png');
		const pdf = await render('pdf');
		await code.click();
		await page.keyboard.press('Shift+ArrowLeft');
		await expect(saveButton).toBeEnabled();
		expect((await position(code)).x).toBeCloseTo(saved.x - 1, 1);
		expect((await render('png')).equals(before)).toBe(true);
		await page.keyboard.press('Escape');
		await expect(saveButton).toBeHidden();
		expect(await position(code)).toEqual(saved);
		expect(await fetchTemplate(request, kind)).toEqual(confirmed);
		expect(writes).toEqual([confirmed.template]);
		expect((await render('png')).equals(before)).toBe(true);
		expect((await render('pdf')).equals(pdf)).toBe(true);
		const download = page.waitForEvent('download');
		await fileMenu(page, 'Сохранить в файл…');
		const savedFile = JSON.parse(
			await readFile(await (await download).path(), 'utf8')
		) as TemplateFile;
		expect(savedFile.template).toEqual(confirmed.template);
	});

	test('act_file_preserves_layout', async ({ page, request }) => {
		const logoPath = '/api/v1/settings/logo';
		const png = Buffer.from(
			'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==',
			'base64'
		);
		expect((await request.put(logoPath, { data: png })).ok()).toBe(true);
		try {
			const client = uniq('Заказчик');
			const order = await createOrder(request, { clientName: client });
			const writes = await start(page);
			const combo = page.getByRole('combobox', { name: 'Заказ для примера' });
			const rendered = page.waitForRequest(
				(r) => r.url().endsWith('/preview') && r.postDataJSON().order_id === order.id
			);
			await combo.fill(client);
			await page.getByRole('option', { name: new RegExp('№ ' + order.id + '\\b') }).click();
			await rendered;
			const logo = shown(page, /Логотип.*клиента/);
			const startY = (await position(logo)).y;
			await logo.click();
			await page.keyboard.press('Shift+ArrowDown');
			await save(page).click();
			await expect(save(page)).toBeHidden();
			const confirmed = (await fetchTemplate(request, kind)).template;
			expect((await position(logo)).y).toBeCloseTo(startY + 1, 1);
			await logo.click();
			await page.keyboard.press('ArrowDown');
			await expect(save(page)).toBeEnabled();
			expect((await position(logo)).y).toBeCloseTo(startY + 1.5, 1);
			await fileMenu(page, 'Сохранить в файл…');
			const question = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
			await expect(question).toBeVisible();
			const download = page.waitForEvent('download');
			await question.getByRole('button', { name: 'Отменить правку' }).click();
			const path = await (await download).path();
			const exported = JSON.parse(await readFile(path, 'utf8')) as TemplateFile;
			expect(exported.format_version).toBe(7);
			expect(exported.template).toEqual(confirmed);
			expect(JSON.stringify(exported)).not.toContain(client);
			expect(writes).toEqual([confirmed]);
			const reset = page.getByRole('button', { name: 'Сбросить к стандартному' });
			await reset.click();
			await expect(reset).toBeDisabled();
			await expect.poll(async () => (await fetchTemplate(request, kind)).custom).toBe(false);
			const standard = await fetchTemplate(request, kind);
			expect((await position(logo)).y).toBeCloseTo(startY, 1);
			await pickFile(page, path);
			await expect(save(page)).toBeEnabled();
			expect((await position(logo)).y).toBeCloseTo(startY + 1, 1);
			expect(await fetchTemplate(request, kind)).toEqual(standard);
			await page.keyboard.press('Escape');
			await expect(save(page)).toBeHidden();
			expect((await position(logo)).y).toBeCloseTo(startY, 1);
			await pickFile(page, path);
			await expect(save(page)).toBeEnabled();
			expect(writes).toEqual([confirmed, standard.template]);
			await save(page).click();
			await expect(save(page)).toBeHidden();
			await page.reload();
			expect((await position(logo)).y).toBeCloseTo(startY + 1, 1);
			expect((await fetchTemplate(request, kind)).template).toEqual(confirmed);
			expect(writes).toEqual([confirmed, standard.template, confirmed]);
		} finally {
			expect(
				(
					await request.delete(logoPath, { headers: { 'Content-Type': 'application/json' } })
				).status()
			).toBe(204);
		}
	});
	test('мышь, быстрые стрелки, Shift, Esc и одна запись для обеих копий', async ({
		page,
		request
	}) => {
		const writes = await start(page);
		const client = barcode(page);
		const service = shown(page, /Штрихкод.*сервиса/);
		const c = await position(client),
			s = await position(service);
		await client.click();
		await page.keyboard.press('Shift+ArrowLeft');
		await page.keyboard.press('ArrowLeft');
		await page.keyboard.press('ArrowLeft');
		await expect(save(page)).toBeEnabled();
		expect((await position(client)).x).toBeCloseTo(c.x - 2, 1);
		expect((await position(service)).x).toBeCloseTo(s.x - 2, 1);
		await page.keyboard.press('ArrowRight');
		await expect(save(page)).toBeEnabled();
		expect((await position(client)).x).toBeCloseTo(c.x - 1.5, 1);
		await page.keyboard.press('Escape');
		await expect(save(page)).toBeHidden();
		expect((await position(client)).x).toBeCloseTo(c.x, 1);
		await drag(page, client, -5, 2);
		await expect(figure(page).locator('svg rect')).toHaveCount(2);
		await page.mouse.up();
		await expect(save(page)).toBeEnabled();
		const result = await position(client);
		expect(Math.abs(result.x - c.x + 5)).toBeLessThan(0.35);
		expect(Math.abs(result.y - c.y - 2)).toBeLessThan(0.35);
		expect((await position(service)).x - s.x).toBeCloseTo(result.x - c.x, 1);
		expect(writes).toHaveLength(0);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		await expect(shifted(page)).toHaveCount(2);
		expect(writes).toHaveLength(1);
		const picture = allBlocks(writes[0]!).find((b) => b.body.type === 'barcode')!.print!.picture!;
		expect(picture.x_mm * 10).toBeCloseTo(Math.round(picture.x_mm * 10), 6);
		await page.getByRole('button', { name: 'Отменить', exact: true }).click();
		expect((await position(client)).x).toBeCloseTo(c.x, 1);
		await page.getByRole('button', { name: 'Повторить', exact: true }).click();
		await expect.poll(async () => (await fetchTemplate(request, kind)).template).toEqual(writes[0]);
		await page.reload();
		expect((await position(client)).x).toBeCloseTo(result.x, 1);
	});
	test('переход строки через скрытые, выбор всей таблицы и каретка', async ({ page }) => {
		const writes = await start(page);
		const source = shown(page, /Значение · Строка 9 · Выполненные работы.*клиента/);
		await source.click();
		await page.keyboard.press('ArrowUp');
		await expect(save(page)).toBeEnabled();
		await expect(shown(page, /Значение · Строка 6 · Выполненные работы/)).toHaveCount(2);
		await expect(shifted(page)).toHaveCount(2);
		await page.keyboard.press('Escape');
		await expect(source).toBeVisible();
		const old = await position(source);
		await page.getByRole('button', { name: 'Вся таблица', exact: true }).click();
		await page.keyboard.press('Shift+ArrowDown');
		await expect(save(page)).toBeEnabled();
		expect((await position(source)).y).toBeCloseTo(old.y + 1, 1);
		await page.getByRole('button', { name: 'Свойства', exact: true }).click();
		const input = props(page)
			.getByRole('group', { name: 'Строка 9', exact: true })
			.getByRole('textbox', { name: 'Название' });
		await input.focus();
		await input.press('End');
		await input.press('ArrowLeft');
		expect(await input.evaluate((e) => (e as HTMLInputElement).selectionStart)).toBe(
			'Выполненные работы'.length - 1
		);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		expect(writes[0]!.blocks[2]!.print?.before_mm).toBe(1);
	});
	async function oldHeader(request: APIRequestContext) {
		const current = await fetchTemplate(request, kind);
		const title = allBlocks(current.standard).find((b) => b.body.type === 'text')!;
		const model: Template = {
			...current.standard,
			blocks: [
				{
					copies: 'both',
					body: {
						type: 'columns',
						gap_mm: 6,
						columns: [
							[{ copies: 'both', body: title.body }],
							[
								{
									copies: 'both',
									body: {
										type: 'barcode',
										height_mm: 12,
										align: 'right',
										digits: true,
										fill: false,
										stretch: false
									}
								},
								{ copies: 'both', body: { type: 'copy_label', align: 'right' } }
							]
						]
					}
				}
			]
		};
		const stored = await request.put('/api/v1/document-templates/' + kind, {
			data: { version: current.version, template: model }
		});
		await expect(stored).toBeOK();
		return model;
	}

	const margins = (page: Page) => page.getByRole('region', { name: 'Отступы', exact: true });
	const marginToggle = (page: Page) => page.getByRole('button', { name: 'Отступы', exact: true });
	const sheetTop = (page: Page) => margins(page).getByRole('textbox', { name: 'Сверху' });

	test('отступы листа и кода видны на двух копиях, печать меняется только по галочке', async ({
		page,
		request
	}) => {
		const writes = await start(page);
		const toggle = marginToggle(page);
		const panel = margins(page);
		const code = barcode(page);
		const service = shown(page, /Штрихкод.*сервиса/);
		const first = await position(code),
			second = await position(service);
		const printout = async (format: 'png' | 'pdf') => {
			const response = await request.get('/api/v1/documents/' + kind + '?format=' + format);
			await expect(response).toBeOK();
			return response.body();
		};
		const [png, pdf] = await Promise.all([printout('png'), printout('pdf')]);
		await toggle.click();
		await expect(toggle).toHaveAttribute('aria-expanded', 'true');
		await expect(panel.getByRole('textbox')).toHaveCount(4);
		await expect(figure(page).locator('svg .copy-boundary')).toHaveCount(2);
		await toggle.click();
		await expect(figure(page).locator('svg .copy-boundary')).toHaveCount(0);
		await expect(save(page)).toBeHidden();
		await code.click();
		await toggle.click();
		const x = panel.getByRole('textbox', { name: 'От левого края экземпляра' });
		await expect(x).toHaveValue('78,5');
		await x.fill('74,5');
		await sheetTop(page).fill('7,5');
		await expect(save(page)).toBeEnabled();
		for (const [locator, where] of [
			[code, first],
			[service, second]
		] as const) {
			const draft = await position(locator);
			expect(draft.x).toBeCloseTo(where.x - 4, 1);
			expect(draft.y).toBeCloseTo(where.y + 1.5, 1);
		}
		expect((await printout('png')).equals(png)).toBe(true);
		expect((await printout('pdf')).equals(pdf)).toBe(true);
		expect(writes).toHaveLength(0);
		await toggle.click();
		await expect(panel).toBeHidden();
		await expect(save(page)).toBeEnabled();
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		expect(writes[0]!.page.margins_mm.top).toBe(7.5);
		expect(allBlocks(writes[0]!).find((b) => b.body.type === 'barcode')?.print?.picture?.x_mm).toBe(
			74.5
		);
		const changed = await printout('png');
		expect(changed.equals(png)).toBe(false);
		await page.reload();
		expect((await position(code)).x).toBeCloseTo(first.x - 4, 1);
		expect((await position(service)).y).toBeCloseTo(second.y + 1.5, 1);
		await code.click();
		await toggle.click();
		await expect(sheetTop(page)).toHaveValue('7,5');
		await expect(x).toHaveValue('74,5');
		expect((await printout('png')).equals(changed)).toBe(true);
		expect(writes).toHaveLength(1);
	});

	test('отступы без выделения на узком экране, ошибка, закрытие панели, Esc и подтверждение', async ({
		page
	}) => {
		await page.setViewportSize({ width: 320, height: 680 });
		const writes = await start(page);
		const initial = await position(barcode(page));
		const toggle = marginToggle(page);
		await toggle.click();
		const top = sheetTop(page);
		await top.fill('8');
		await expect(save(page)).toBeEnabled();
		await top.fill('85');
		await expect(save(page)).toBeDisabled();
		await toggle.click();
		await expect(save(page)).toBeDisabled();
		await toggle.click();
		await expect(top).toHaveValue('85');
		await top.press('Escape');
		await expect(save(page)).toBeHidden();
		await expect(top).toHaveValue('6');
		expect(await position(barcode(page))).toEqual(initial);
		await top.fill('7,5');
		await expect(save(page)).toBeEnabled();
		expect(writes).toHaveLength(0);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		expect(writes[0]!.page.margins_mm.top).toBe(7.5);
		await barcode(page).click();
		await expect(margins(page).getByRole('textbox', { name: 'От верха участка' })).toBeVisible();
		expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
			320
		);
	});

	test('отступы переживают отказ в автосохранении и ждут отдельного подтверждения', async ({
		page
	}) => {
		const writes = await start(page);
		const values = () => writes.map((t) => t.page.margins_mm.top);
		await marginToggle(page).click();
		await page.getByRole('button', { name: 'Свойства', exact: true }).click();
		const top = sheetTop(page);
		const gate = Promise.withResolvers<void>();
		await page.route(
			'**/api/v1/document-templates/' + kind,
			async (route) => {
				await gate.promise;
				await route.fulfill({
					status: 403,
					json: { code: 'forbidden', message: 'Нет права', fields: [] }
				});
			},
			{ times: 1 }
		);
		try {
			await props(page).getByRole('textbox', { name: 'Сверху' }).fill('7');
			await expect.poll(values).toEqual([7]);
			await top.fill('8,5');
			await expect(save(page)).toBeDisabled();
			await page.getByRole('link', { name: 'Документы и реквизиты' }).first().click();
			const dialog = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
			await dialog.getByRole('button', { name: 'Остаться' }).click();
			await expect(dialog).toBeHidden();
		} finally {
			gate.resolve();
		}
		const retry = page.getByRole('button', { name: 'Повторить сохранение', exact: true });
		await expect(retry).toBeVisible();
		await expect(top).toHaveValue('8,5');
		await expect(save(page)).toBeDisabled();
		expect(values()).toEqual([7]);
		await retry.click();
		await expect(save(page)).toBeEnabled();
		expect(values()).toEqual([7, 7]);
		await expect(top).toHaveValue('8,5');
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(values()).toEqual([7, 7, 8.5]);
	});

	test('отступы штрихкода в прежней колонке не меняют раскладку', async ({ page, request }) => {
		const old = await oldHeader(request);
		const writes = await start(page);
		const code = barcode(page);
		const base = await position(code);
		await code.click();
		await marginToggle(page).click();
		const group = margins(page).getByRole('group', { name: /Штрихкод.*колонка 2/ });
		await expect(figure(page).locator('svg .column-boundary.active')).toHaveCount(2);
		await group.getByRole('textbox', { name: 'Справа' }).fill('2');
		await group.getByRole('textbox', { name: 'Перед блоком' }).fill('1,5');
		await expect(save(page)).toBeEnabled();
		expect((await position(code)).x).toBeCloseTo(base.x - 2, 1);
		expect((await position(code)).y).toBeCloseTo(base.y + 1.5, 1);
		expect(writes).toHaveLength(0);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		const expected = structuredClone(old);
		const block = allBlocks(expected).find((b) => b.body.type === 'barcode')!;
		block.print = { band: false, keep_next: false, right_mm: 2, before_mm: 1.5 };
		expect(writes).toEqual([expected]);
		await page.reload();
		expect((await position(code)).x).toBeCloseTo(base.x - 2, 1);
	});

	test('в прежних колонках край текста и ввод отступов учитываются при следующем движении', async ({
		page,
		request
	}) => {
		const original = await oldHeader(request);
		const writes = await start(page);
		const title = shown(page, /Текст · .*сервиса/).first();
		await drag(page, title, 2, -1.3);
		await expect(figure(page).getByText('×', { exact: true })).toHaveCount(2);
		await expect(page.getByText(/Опустите на/)).toBeVisible();
		await page.mouse.up();
		await expect(save(page)).toBeHidden();
		const code = barcode(page);
		await code.click();
		await marginToggle(page).click();
		const group = margins(page).getByRole('group', { name: /Штрихкод.*колонка 2/ });
		const left = group.getByRole('textbox', { name: 'Слева' });
		const right = group.getByRole('textbox', { name: 'Справа' });
		await left.fill('2');
		await right.fill('3');
		await expect(save(page)).toBeEnabled();
		const base = await position(code);
		await code.click();
		await page.keyboard.press('Shift+ArrowRight');
		await expect(save(page)).toBeEnabled();
		await expect(left).toHaveValue('2');
		await expect(right).toHaveValue('2');
		expect((await position(code)).x).toBeCloseTo(base.x + 1, 1);
		await page.keyboard.press('Shift+ArrowLeft');
		await expect(save(page)).toBeEnabled();
		await expect(left).toHaveValue('2');
		await expect(right).toHaveValue('3');
		await page.keyboard.press('Escape');
		await expect(save(page)).toBeHidden();
		await expect(left).toHaveValue('0');
		await expect(right).toHaveValue('0');
		expect(writes).toEqual([]);
		expect((await fetchTemplate(request, kind)).template).toEqual(original);
	});
	test('старая шапка показывает обе колонки и возвращает только отклонённое движение', async ({
		page,
		request
	}) => {
		await oldHeader(request);
		const writes = await start(page);
		const code = barcode(page);
		const original = await position(code);
		await drag(page, code, -50, -1);
		await expect(figure(page).getByText('×', { exact: true })).toHaveCount(2);
		await expect(figure(page).locator('svg .column-boundary')).toHaveCount(4);
		await expect(page.getByText(/Опустите на .*колонке 2/)).toBeVisible();
		await page.mouse.up();
		await expect(page.getByText(/Возвращено предыдущее положение/)).toBeVisible();
		await expect(figure(page).getByText('×', { exact: true })).toHaveCount(0);
		await expect(save(page)).toBeHidden();
		expect(await position(code)).toEqual(original);
		await drag(page, code, -3, 1);
		await expect(figure(page).getByText('✓', { exact: true })).toHaveCount(2);
		await page.mouse.up();
		await expect(save(page)).toBeEnabled();
		const last = await position(code);
		expect(last.x).toBeLessThan(original.x - 2);
		await drag(page, code, -50, 0);
		await expect(page.getByText(/Штрихкод не помещается в колонке 2/)).toBeVisible();
		await page.mouse.up();
		await expect(figure(page).getByText('×', { exact: true })).toHaveCount(0);
		await expect(save(page)).toBeEnabled();
		expect(await position(code)).toEqual(last);
		expect(writes).toEqual([]);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		expect(writes[0]!.blocks[0]!.print?.band).toBeFalsy();
		await page.reload();
		expect(await position(code)).toEqual(last);
	});
	test('за границей, в защитном поле QR и после прерывания жеста', async ({ page, request }) => {
		const { firm_links: links } = (await (await request.get('/api/v1/settings')).json()) as {
			firm_links: { id: string; name: string; url: string; enabled: boolean }[];
		};
		const update = async (firm_links: typeof links) =>
			expect((await request.patch('/api/v1/settings', { data: { firm_links } })).ok()).toBe(true);
		await update(
			links.map((l) =>
				l.id === 'yandex_maps'
					? { ...l, url: 'https://example.test/' + uniq('maps'), enabled: true }
					: l
			)
		);
		try {
			const writes = await start(page);
			const qr = shown(page, /QR-код.*клиента/);
			await qr.click();
			await page.keyboard.press('ArrowRight');
			await expect(page.getByText(/выходит за границы экземпляра/)).toBeVisible();
			await expect(save(page)).toBeHidden();
			await expect(qr).toBeVisible();
			await qr.click();
			await page.keyboard.press('Shift+ArrowLeft');
			await expect(save(page)).toBeEnabled();
			const before = await position(qr);
			await drag(page, qr, -8, 4);
			await qr.dispatchEvent('pointercancel', { pointerId: 1 });
			await page.mouse.up();
			await expect(save(page)).toBeEnabled();
			expect((await position(qr)).x).toBeCloseTo(before.x, 1);
			await qr.click();
			await page.keyboard.press('ArrowLeft');
			await expect(page.getByText(/защитное поле QR-кода/)).toBeVisible();
			await expect(save(page)).toBeEnabled();
			await expect(page.getByText('Проверяю правку…')).toBeHidden();
			expect(await position(qr)).toEqual(before);
			await page.keyboard.press('ArrowRight');
			await expect(save(page)).toBeEnabled();
			expect((await position(qr)).x).toBeCloseTo(before.x + 0.5, 1);
			expect(writes).toHaveLength(0);
			await page.keyboard.press('Escape');
		} finally {
			await update(links);
		}
	});
	test('перетаскивание в новый участок и защита его структуры в списке', async ({ page }) => {
		const writes = await start(page);
		const code = barcode(page);
		await drag(page, code, -8, 36);
		await page.mouse.up();
		await expect(save(page)).toBeEnabled();
		await expect(shifted(page)).toHaveCount(2);
		expect(writes).toHaveLength(0);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		const model = writes[0]!;
		expect(model.blocks.filter((b) => b.print?.band)).toHaveLength(2);
		expect(allBlocks(model).filter((b) => b.body.type === 'barcode')).toHaveLength(1);
		await openPanels(page);
		await blocks(page).getByRole('button', { name: 'Действия: Штрихкод', exact: true }).click();
		await expect(page.getByRole('menuitem', { name: 'Удалить' })).toBeVisible();
		await expect(page.getByRole('menuitem', { name: /Вынести|Дублировать/ })).toHaveCount(0);
		await page.keyboard.press('Escape');
		await addBlock(page, 'Текст');
		await expect.poll(() => writes.length).toBe(2);
		const added = writes[1]!;
		expect(added.blocks.some((b) => b.body.type === 'text' && b.body.text === 'Текст')).toBe(true);
	});

	test('несколько быстрых нажатий переносят строку и сохраняют её выбор до ответа', async ({
		page
	}) => {
		const writes = await start(page);
		const source = shown(page, /Значение · Строка 9 · Выполненные работы.*клиента/);
		await source.click();
		await page.keyboard.press('ArrowUp');
		await page.keyboard.press('ArrowUp');
		await page.keyboard.press('ArrowUp');
		await expect(save(page)).toBeEnabled();
		await expect(shown(page, /Значение · Строка 4 · Выполненные работы/)).toHaveCount(2);
		await expect(shifted(page)).toHaveCount(2);
		expect(writes).toHaveLength(0);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		const rows = writes[0]!.blocks[2]!.body;
		expect(rows.type === 'fields' && rows.rows[3]?.label).toBe('Выполненные работы');
		await page.getByRole('button', { name: 'Отменить', exact: true }).click();
		await expect(source).toHaveAttribute('aria-pressed', 'true');
	});
	test('Esc во время жеста не создаёт черновик при отпускании мыши', async ({ page }) => {
		const writes = await start(page);
		const code = barcode(page);
		const initial = await position(code);
		await drag(page, code, -9, 1);
		await expect(figure(page).locator('svg rect')).toHaveCount(2);
		await page.keyboard.press('Escape');
		await page.mouse.up();
		await expect(figure(page).locator('svg rect')).toHaveCount(0);
		await expect(save(page)).toHaveCount(0);
		expect(await position(code)).toEqual(initial);
		expect(writes).toHaveLength(0);
	});
	test('строка мышью переходит через две скрытые с линией вставки в каждой копии', async ({
		page
	}) => {
		const writes = await start(page);
		const source = shown(page, /Значение · Строка 9 · Выполненные работы.*клиента/);
		const prior = shown(page, /Значение · Строка 6 · Серийный номер.*клиента/);
		const from = await position(source);
		const to = await position(prior);
		await drag(page, source, 0, to.y - from.y);
		await expect(figure(page).locator('svg line')).toHaveCount(2);
		await page.mouse.up();
		await expect(save(page)).toBeEnabled();
		await expect(shown(page, /Значение · Строка 6 · Выполненные работы/)).toHaveCount(2);
		await expect(shifted(page)).toHaveCount(2);
		expect(writes).toHaveLength(0);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		const body = writes[0]!.blocks[2]!.body;
		expect(body.type === 'fields' && body.rows.slice(5, 9).map((r) => r.label)).toEqual([
			'Выполненные работы',
			'Серийный номер',
			'Исходный заказ',
			'Решение по гарантии'
		]);
	});
	test('перетаскивание заголовка за таблицу показывает линию и меняет порядок', async ({
		page
	}) => {
		const writes = await start(page);
		const heading = shown(page, /Текст · Акт выдачи.*клиента/);
		const table = shown(page, /Значение · Строка 9 · Выполненные работы.*клиента/);
		const dy = (await position(table)).y - (await position(heading)).y;
		await drag(page, heading, 0, dy);
		await expect(figure(page).locator('svg line')).toHaveCount(2);
		await page.mouse.up();
		await expect(save(page)).toBeEnabled();
		expect((await position(heading)).y).toBeGreaterThan((await position(table)).y);
		await expect(shifted(page)).toHaveCount(2);
		expect(writes).toHaveLength(0);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes[0]!.blocks[2]!.body.type).toBe('text');
		expect(writes[0]!.blocks[1]!.body.type).toBe('fields');
	});

	test('серия в обратную сторону возвращает строку без записи, смена пути не теряет блок', async ({
		page
	}) => {
		const writes = await start(page);
		const source = shown(page, /Значение · Строка 9 · Выполненные работы.*клиента/);
		await source.click();
		for (const key of ['ArrowUp', 'ArrowDown'])
			for (let i = 0; i < 3; i++) await page.keyboard.press(key);
		await expect(save(page)).toBeEnabled();
		await expect(source).toHaveAttribute('aria-pressed', 'true');
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(0);
		const fault = shown(page, /Текст · Неисправность.*клиента/);
		await fault.click();
		await page.keyboard.press('ArrowUp');
		await page.keyboard.press('ArrowUp');
		await page.keyboard.press('ArrowRight');
		await expect(save(page)).toBeEnabled();
		await expect(fault).toHaveAttribute('aria-pressed', 'true');
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		expect(writes[0]!.blocks[2]!.body).toMatchObject({
			type: 'text',
			text: expect.stringMatching(/^Неисправность/)
		});
		expect(writes[0]!.blocks[2]!.print?.left_mm).toBe(0.5);
	});
	test('первый сдвиг прежнего шаблона объясняет перенос экземпляра вправо и отменяется', async ({
		page,
		request
	}) => {
		const current = await fetchTemplate(request, kind);
		const preset = current.presets.find((p) => p.name === 'Как в MyWork 2')!.template;
		const response = await request.put('/api/v1/document-templates/' + kind, {
			data: { version: current.version, template: preset }
		});
		expect(response.ok()).toBe(true);
		const writes = await start(page);
		const code = barcode(page);
		const old = await position(code);
		expect(old.x).toBeLessThan(148.5);
		await code.click();
		await page.keyboard.press('ArrowLeft');
		await expect(save(page)).toBeEnabled();
		const note = page.getByText(/Экземпляр клиента перенесён вправо/);
		await expect(note).toBeVisible();
		expect((await position(code)).x - old.x).toBeCloseTo(144, 1);
		await page.keyboard.press('Escape');
		await expect(save(page)).toBeHidden();
		await expect(note).toHaveCount(0);
		expect(await position(code)).toEqual(old);
		expect(writes).toHaveLength(0);
		expect((await fetchTemplate(request, kind)).template).toEqual(preset);
	});
	async function qrTemplate(request: APIRequestContext, adjust?: (model: Template) => void) {
		const { template, version } = await fetchTemplate(request, kind);
		const code = allBlocks(template).find((b) => b.body.type === 'qr')!;
		if (code.body.type !== 'qr') throw Error();
		code.body.link = 'https://example.test/repair';
		adjust?.(template);
		const next = await request.put('/api/v1/document-templates/' + kind, {
			data: { template, version }
		});
		expect(next.ok(), await next.text()).toBe(true);
		return template;
	}
	test('в одиночном акте выдачи QR занимает место скрытого штрихкода', async ({
		page,
		request
	}) => {
		await qrTemplate(request, (template) => {
			template.layout = 'one_per_page';
			allBlocks(template).find((b) => b.body.type === 'barcode')!.copies = 'service';
		});
		await page.goto('/templates/' + kind);
		const qr = shown(page, /QR-код/);
		const before = await position(qr);
		await expect(shown(page, /Штрихкод/)).toHaveCount(0);
		await qr.click();
		for (let i = 0; i < 4; i++) await page.keyboard.press('Shift+ArrowLeft');
		await expect(save(page)).toBeEnabled();
		expect((await position(qr)).x).toBeCloseTo(before.x - 4, 1);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		const stored = allBlocks((await fetchTemplate(request, kind)).template);
		expect(stored.find((b) => b.body.type === 'qr')?.print?.picture?.x_mm).toBe(117.5);
		await page.reload();
		expect((await position(qr)).x).toBeCloseTo(before.x - 4, 1);
	});

	const rightQr = (page: Page) => shown(page, /QR-код.*клиента/);
	async function pressOn(page: Page, button: Locator, inset?: number) {
		await button.scrollIntoViewIfNeeded();
		const box = (await button.boundingBox())!;
		const px = (await figure(page).first().getByRole('img').boundingBox())!.width / 297;
		const x = box.x + box.width / 2,
			y = box.y + (inset === undefined ? box.height / 2 : inset * px);
		await page.mouse.move(x, y);
		await page.mouse.down();
		return (dx: number, dy: number) => page.mouse.move(x + dx * px, y + dy * px, { steps: 8 });
	}

	for (const mode of ['захват', 'движение', 'фокус'] as const)
		test('другая цель и стрелка · ' + mode, async ({ page, request }) => {
			await qrTemplate(request);
			const writes = await start(page);
			const code = barcode(page),
				target = rightQr(page);
			const before = await position(code),
				qr = await position(target);
			await code.click();
			if (mode === 'фокус') {
				await target.focus();
				await page.keyboard.press('ArrowLeft');
				await expect(target).toBeFocused();
				await expect(save(page)).toHaveCount(0);
			} else {
				const move = await pressOn(page, target);
				if (mode === 'движение') await move(0, 2);
				await page.keyboard.press('ArrowLeft');
				if (mode === 'захват') await move(0, 2);
				await page.mouse.up();
				await expect(save(page)).toBeEnabled();
				expect((await position(target)).y).toBeGreaterThan(qr.y + 1.5);
				await expect(target).toHaveAttribute('aria-pressed', 'true');
			}
			expect(await position(code)).toEqual(before);
			expect(writes).toEqual([]);
			await page.keyboard.press('Escape');
		});
	for (const mode of ['быстро', 'Shift', 'мышь'] as const)
		test('подъём над шапкой расходует отступ · ' + mode, async ({ page }) => {
			const writes = await start(page);
			const title = shown(page, /Текст · Акт выдачи.*клиента/);
			await title.click();
			const shift = mode === 'Shift' ? 'Shift+' : '';
			await page.keyboard.press(shift + 'ArrowDown');
			await expect(save(page)).toBeEnabled();
			if (mode === 'мышь') {
				await drag(page, title, 0, -13);
				await page.mouse.up();
			} else {
				await page.keyboard.press(shift + 'ArrowUp');
				await page.keyboard.press('ArrowUp');
			}
			await expect(save(page)).toBeEnabled();
			expect(writes).toHaveLength(0);
			await save(page).click();
			await expect(save(page)).toBeHidden();
			expect(writes).toHaveLength(1);
			expect(writes[0]!.blocks[0]!.body.type).toBe('text');
			expect(writes[0]!.blocks[0]!.print?.before_mm ?? 0).toBe(0);
		});
	test('положение возле цифр штрихкода можно исправить без потери первого шага', async ({
		page,
		request
	}) => {
		await qrTemplate(request);
		const writes = await start(page);
		const qr = rightQr(page);
		await qr.click();
		await page.keyboard.press('Shift+ArrowLeft');
		await expect(save(page)).toBeEnabled();
		const statuses: number[] = [];
		page.on('response', (r) => {
			if (r.url().endsWith('/preview')) statuses.push(r.status());
		});
		const move = await pressOn(page, qr, 1);
		await move(-4, 13);
		await page.mouse.up();
		await expect(page.getByText(/перекрывают друг друга/).first()).toBeVisible();
		await expect(save(page)).toBeEnabled();
		await expect(qr).toBeVisible();
		for (let i = 0; i < 8; i++) await page.keyboard.press('Shift+ArrowDown');
		await expect(save(page)).toBeEnabled();
		expect(statuses).not.toContain(422);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toHaveLength(1);
		expect(allBlocks(writes[0]!).find((b) => b.body.type === 'qr')!.print!.picture).toMatchObject({
			x_mm: 120.5,
			y_mm: 8
		});
	});
	function emptyBand(model: Template): Block {
		const band = structuredClone(model.blocks[0]!);
		if (band.body.type !== 'columns') throw Error();
		band.body.columns = [[], []];
		band.print!.gap_mm = 1.5;
		return band;
	}
	test('отказ 422 возвращает последнюю правку только по новой карте', async ({ page, request }) => {
		await qrTemplate(request, (model) => {
			const extra = emptyBand(model);
			const count = 200 - allBlocks(model).length;
			for (let i = 0; i < count; i++) model.blocks.push(extra);
		});
		const writes = await start(page);
		const qr = rightQr(page);
		await qr.click();
		await page.keyboard.press('Shift+ArrowLeft');
		await expect(save(page)).toBeEnabled();
		const prior = await position(qr);
		const failed = page.waitForResponse((r) => r.url().endsWith('/preview') && r.status() === 422);
		const statuses: number[] = [];
		page.on('response', (r) => {
			if (r.url().endsWith('/preview')) statuses.push(r.status());
		});
		await drag(page, qr, -8, 36);
		await page.mouse.up();
		await failed;
		await expect(save(page)).toBeDisabled();
		await expect.poll(() => statuses).toEqual([422, 200]);
		await expect(qr).toHaveAttribute('aria-pressed', 'true');
		expect(await position(qr)).toEqual(prior);
		await expect(save(page)).toBeEnabled();
		await page.keyboard.press('ArrowDown');
		await expect(save(page)).toBeEnabled();
		expect(writes).toEqual([]);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(allBlocks(writes[0]!).find((b) => b.body.type === 'qr')!.print!.picture).toMatchObject({
			x_mm: 120.5,
			y_mm: 0.5
		});
	});
	test('возврат QR в шапку убирает только временный участок', async ({ page, request }) => {
		const initial = await qrTemplate(request, (model) => {
			model.blocks.splice(4);
			model.blocks[0]!.print!.before_mm = 3;
			model.blocks.push(emptyBand(model));
		});
		const writes = await start(page);
		const qr = rightQr(page);
		const old = await position(qr);
		const previews: Template[] = [];
		page.on('request', (r) => {
			if (r.url().endsWith('/preview'))
				previews.push((r.postDataJSON() as { template: Template }).template);
		});
		for (let i = 0; i < 4; i++) {
			const dy = i % 2 === 0 ? 36 : old.y - (await position(qr)).y - 1;
			await drag(page, qr, 0, dy);
			await page.mouse.up();
			await expect(save(page)).toBeEnabled();
			await expect(qr).toHaveAttribute('aria-pressed', 'true');
			const result = previews.at(-1)!;
			expect(result.blocks.length).toBe(initial.blocks.length + (i % 2 === 0 ? 1 : 0));
			expect(result.blocks.at(-1)).toEqual(initial.blocks.at(-1));
			if (i % 2 !== 0) expect(result).toEqual(initial);
		}
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual([]);
	});
	test('фокус по Tab не двигает выделенный ранее код и не теряется', async ({
		page,
		request,
		browserName
	}) => {
		await qrTemplate(request);
		const writes = await start(page);
		const code = barcode(page);
		await code.click();
		await expect(code).toBeFocused();
		// Как в print.spec.ts, WebKit на Mac включает кнопки в обход через Option+Tab.
		const tab = browserName === 'webkit' && process.platform === 'darwin' ? 'Alt+Tab' : 'Tab';
		await page.keyboard.press(tab);
		const focused = figure(page).locator('button:focus');
		await expect(focused).toHaveAttribute('aria-pressed', 'false');
		const label = await focused.getAttribute('aria-label');
		await page.keyboard.press('ArrowLeft');
		await expect(focused).toHaveAttribute('aria-label', label!);
		await expect(focused).toBeInViewport();
		await expect(save(page)).toHaveCount(0);
		await expect(code).toHaveAttribute('aria-pressed', 'true');
		await page.keyboard.press('Enter');
		await expect(focused).toHaveAttribute('aria-pressed', 'true');
		await expect(code).toHaveAttribute('aria-pressed', 'false');
		expect(writes).toEqual([]);
	});
	for (const mode of ['до запроса', 'после запроса', 'Остаться', 'Отменить правку'] as const)
		test('поздний 422 и следующее действие · ' + mode, async ({ page, request }) => {
			const initial = await qrTemplate(request, (model) => {
				model.blocks.splice(4);
				const extra = emptyBand(model);
				const count = 200 - allBlocks(model).length;
				for (let i = 0; i < count; i++) model.blocks.push(extra);
			});
			const writes = await start(page);
			const ask = mode === 'Остаться' || mode === 'Отменить правку';
			if (ask) await page.getByRole('button', { name: 'Блоки', exact: true }).click();
			const qr = rightQr(page);
			await qr.click();
			await page.keyboard.press('ArrowDown');
			await expect(save(page)).toBeEnabled();
			const previous = await position(qr);
			const statuses: number[] = [];
			page.on('response', (r) => {
				if (r.url().endsWith('/preview')) statuses.push(r.status());
			});
			const gate = Promise.withResolvers<void>();
			let status = 0;
			let count = 0;
			await page.route(
				'**/document-templates/' + kind + '/preview',
				async (route) => {
					const response = await route.fetch();
					count = allBlocks(
						(route.request().postDataJSON() as { template: Template }).template
					).length;
					status = response.status();
					await gate.promise;
					await route.fulfill({ response });
				},
				{ times: 1 }
			);
			const question = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
			try {
				if (ask) {
					await drag(page, qr, -8, 36);
					await page.mouse.up();
				} else {
					for (let i = 0; i < 25; i++) await page.keyboard.press('Shift+ArrowDown');
					if (mode === 'до запроса') await page.keyboard.press('ArrowRight');
				}
				await expect.poll(() => status).toBe(422);
				expect(count).toBe(201);
				if (mode === 'после запроса') await page.keyboard.press('ArrowRight');
				if (ask) {
					await blocks(page)
						.getByRole('button', { name: /^Текст · Акт выдачи/ })
						.first()
						.click();
					await expect(question).toBeVisible();
				}
				gate.resolve();
				await expect.poll(() => statuses[0]).toBe(422);
				if (ask) {
					await expect(
						question.getByRole('button', { name: 'Сохранить', exact: true })
					).toBeDisabled();
					await question.getByRole('button', { name: mode, exact: true }).click();
					await expect(question).toBeHidden();
				}
				await expect.poll(() => statuses).toEqual([422, 200]);
				expect(writes).toEqual([]);
				if (mode === 'Отменить правку') {
					await expect(save(page)).toBeHidden();
					expect((await fetchTemplate(request, kind)).template).toEqual(initial);
					await barcode(page).click();
					await page.keyboard.press('ArrowLeft');
				} else {
					await expect(qr).toHaveAttribute('aria-pressed', 'true');
					expect(await position(qr)).toEqual(previous);
					await expect(save(page)).toBeEnabled();
					await page.getByRole('button', { name: 'Сдвинуть вниз', exact: true }).click();
				}
				await expect(save(page)).toBeEnabled();
				await save(page).click();
				await expect(save(page)).toBeHidden();
				expect(writes).toHaveLength(1);
				const blocksAfter = allBlocks(writes[0]!);
				expect(blocksAfter).toHaveLength(200);
				const cancelled = mode === 'Отменить правку';
				expect(blocksAfter.find((b) => b.body.type === 'qr')!.print!.picture).toMatchObject({
					x_mm: 121.5,
					y_mm: cancelled ? 0 : 1
				});
				expect(blocksAfter.find((b) => b.body.type === 'barcode')!.print!.picture!.x_mm).toBe(
					cancelled ? 78 : 78.5
				);
			} finally {
				gate.resolve();
			}
		});
});

test.describe('ввод на листе', () => {
	const kind = 'intake_act';
	const endpoint = '/api/v1/document-templates/' + kind;
	const preview = (page: Page) => page.getByRole('region', { name: 'Превью' });
	const pick = (page: Page, name: RegExp) =>
		preview(page).getByRole('figure').getByRole('button', { name }).last();
	const input = (page: Page) => preview(page).getByRole('textbox');
	const save = (page: Page) =>
		page.getByRole('main').getByRole('button', { name: 'Сохранить', exact: true });
	const contract = (page: Page) => pick(page, /договор_приёма.*клиента/);
	const heading = (page: Page) => pick(page, /Текст · Акт приёма.*клиента/);
	const settings = async (request: APIRequestContext) =>
		(await (await request.get('/api/v1/settings')).json()) as AppSettings;
	async function setTerms(
		request: APIRequestContext,
		group: 'intake' | 'issue',
		text: string,
		formatted: boolean
	) {
		const current = await settings(request);
		const field = `${group}_terms` as const;
		const response = await request.patch('/api/v1/settings', {
			data: {
				[field]: text,
				[`${field}_guard`]: {
					expected: { text: current[field], formatted: current[`${field}_formatted`] },
					formatted
				}
			}
		});
		expect(response.ok(), await response.text()).toBe(true);
	}
	async function start(page: Page) {
		const writes: string[] = [];
		page.on('request', (r) => {
			if (r.method() === 'PUT' && r.url().endsWith(endpoint)) writes.push('PUT');
			if (r.method() === 'PATCH' && r.url().endsWith('/api/v1/settings')) writes.push('PATCH');
		});
		await page.goto('/templates/' + kind);
		return writes;
	}
	test.afterEach(({ request }) => restoreStandard(request, kind));

	test('Esc в диалоге, меню файла и масштабе не отменяет черновик свойств', async ({ page }) => {
		const writes = await start(page);
		await heading(page).click();
		await preview(page).getByRole('button', { name: 'Править на листе' }).click();
		const field = props(page).getByRole('textbox', { name: 'Текст', exact: true });
		const mine = uniq('Заголовок');
		await field.fill(mine);
		await page.getByRole('link', { name: 'Документы и реквизиты' }).first().click();
		const question = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		await question.getByRole('button', { name: 'Остаться' }).press('Escape');
		await expect(question).toBeHidden();
		await expect(field).toHaveValue(mine);
		for (const menu of [
			page.getByRole('button', { name: 'Файл', exact: true }),
			preview(page).getByRole('combobox', { name: 'Масштаб' })
		]) {
			await menu.click();
			await expect(menu).toHaveAttribute('aria-expanded', 'true');
			await page.keyboard.press('Escape');
			await expect(menu).toHaveAttribute('aria-expanded', 'false');
			await expect(field).toHaveValue(mine);
		}
		await field.press('Escape');
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual([]);
	});
	test('текст и оформление обеих копий подтверждаются вместе', async ({ page, request }) => {
		const before = await fetchTemplate(request, kind);
		const writes = await start(page);
		await heading(page).dblclick();
		const field = input(page);
		await expect(field).toBeFocused();
		await expect(field).toHaveValue('Акт приёма № {заказ.номер} от {документ.дата}');
		await expect(preview(page).getByRole('img', { name: 'Результат подстановки' })).toBeVisible();
		const text = uniq('Новый акт') + ' № {заказ.номер}';
		await field.fill(text);
		await field.press('ArrowLeft');
		await expect(save(page)).toBeEnabled();
		await expect(field).toBeFocused();
		expect(await field.evaluate((e) => (e as HTMLTextAreaElement).selectionStart)).toBe(
			text.length - 1
		);
		await expect(
			preview(page).getByRole('figure').getByRole('button', { pressed: true })
		).toHaveCount(2);
		await page.getByRole('button', { name: 'Свойства', exact: true }).click();
		await expect(props(page).getByRole('textbox', { name: 'Текст', exact: true })).toHaveValue(
			text
		);
		const size = props(page).getByRole('textbox', { name: 'Размер, пт' });
		await size.fill('12');
		await props(page).getByRole('switch', { name: 'В рамке' }).click();
		await props(page).getByRole('textbox', { name: 'Отступ перед блоком, мм' }).fill('1,5');
		await size.fill('123');
		await expect(save(page)).toBeDisabled();
		await size.fill('12');
		await expect(save(page)).toBeEnabled();
		expect(writes).toEqual([]);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual(['PUT']);
		const after = await fetchTemplate(request, kind);
		expect(after.template.blocks).toContainEqual(
			expect.objectContaining({
				body: expect.objectContaining({ text, size_pt: 12, frame: false }),
				print: expect.objectContaining({ before_mm: 1.5 })
			})
		);
		await page.getByRole('button', { name: 'Отменить', exact: true }).click();
		await expect
			.poll(async () => (await fetchTemplate(request, kind)).template)
			.toEqual(before.template);
	});
	test('общий договор после Enter и Esc отправляет только выбранную пару', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		try {
			const writes = await start(page);
			await contract(page).press('Enter');
			const field = input(page);
			await expect(field).toBeFocused();
			await expect(field).toHaveValue(before.intake_terms);
			await expect(page.getByText(/Текст подставляется в .*Акт приёма/)).toBeVisible();
			await field.fill(uniq('Временный текст'));
			await field.press('Escape');
			await expect(save(page)).toBeHidden();
			await contract(page).dblclick();
			await expect(field).toHaveValue(before.intake_terms);
			const mine = uniq('Условия');
			await field.fill(mine);
			await field.press('End');
			await field.press('Enter');
			await field.pressSequentially('2. Конец');
			await expect(field).toHaveValue(mine + '\n2. Конец');
			const back = page.getByRole('link', { name: 'Документы и реквизиты' }).first();
			await back.click();
			const dialog = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
			await dialog.getByRole('button', { name: 'Остаться' }).press('Escape');
			await expect(dialog).toBeHidden();
			await expect(field).toHaveValue(mine + '\n2. Конец');
			await expect(save(page)).toBeEnabled();
			expect(writes).toEqual([]);
			const sent = page.waitForRequest((r) => r.method() === 'PATCH');
			await save(page).click();
			expect((await sent).postDataJSON()).toEqual({
				intake_terms: mine + '\n2. Конец',
				intake_terms_guard: {
					expected: { text: before.intake_terms, formatted: before.intake_terms_formatted },
					formatted: before.intake_terms_formatted
				}
			});
			await expect(save(page)).toBeHidden();
			await contract(page).press('Enter');
			await expect(field).toHaveValue(mine + '\n2. Конец');
			await field.press('Escape');
			expect(writes).toEqual(['PATCH']);
			expect((await settings(request)).issue_terms).toBe(before.issue_terms);
		} finally {
			await setTerms(request, 'intake', before.intake_terms, before.intake_terms_formatted);
		}
	});
	test('замена выражения в свойствах после паузы меняет группу всех частей', async ({
		page,
		request
	}) => {
		const writes = await start(page);
		await contract(page).click();
		await page.getByRole('button', { name: 'Свойства', exact: true }).click();
		const field = props(page).getByRole('textbox', { name: 'Текст', exact: true });
		await field.fill('{фирма.');
		await expect.poll(() => writes.length).toBe(1);
		await field.pressSequentially('договор_выдачи}');
		await expect.poll(() => writes.length).toBe(2);
		const after = await fetchTemplate(request, kind);
		expect(
			after.template.blocks.filter((b) => b.print?.terms).map((b) => b.print!.terms!.group)
		).toEqual(['issue', 'issue', 'issue']);
		await pick(page, /договор_выдачи.*клиента/).press('Enter');
		await expect(input(page)).toHaveAccessibleName('Условия выдачи');
		await input(page).press('Escape');
		expect(writes).toEqual(['PUT', 'PUT']);
	});
	test('после 403 в свойствах ввод доступен для копирования без автоматического PUT', async ({
		page
	}) => {
		const writes = await start(page);
		await heading(page).click();
		await preview(page).getByRole('button', { name: 'Править на листе' }).click();
		const mine = uniq('Заголовок') + ' {заказ.номер}';
		await props(page).getByRole('textbox', { name: 'Текст', exact: true }).fill(mine);
		await props(page).getByRole('textbox', { name: 'Размер, пт' }).fill('10');
		await page.route('**/api/v1/auth/me', (route) => route.abort(), { times: 1 });
		await page.route(
			'**' + endpoint,
			(route) =>
				route.fulfill({
					status: 403,
					json: { code: 'forbidden', message: 'Нет права', fields: [] }
				}),
			{ times: 1 }
		);
		await save(page).click();
		const recovery = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
		await expect(recovery).toHaveValue(mine);
		await expect(recovery).not.toBeEditable();
		await recovery.focus();
		await recovery.press('ControlOrMeta+a');
		expect(await recovery.evaluate((el) => (el as HTMLTextAreaElement).selectionEnd)).toBe(
			mine.length
		);
		await recovery.press('Escape');
		await expect(recovery).toHaveValue(mine);
		await expect(save(page)).toBeDisabled();
		await page.getByRole('button', { name: 'Проверить права' }).click();
		await expect(save(page)).toBeEnabled();
		expect(writes).toEqual(['PUT']);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual(['PUT', 'PUT']);
	});
	test('исходник Typst с листа требует подтверждения после исправления диагностики', async ({
		page,
		request
	}) => {
		const before = await fetchTemplate(request, kind);
		const template = {
			...before.standard,
			blocks: [{ copies: 'both', body: { type: 'typst_code', code: '#text[Блок]' } }]
		};
		expect(
			(await request.put(endpoint, { data: { template, version: before.version } })).ok()
		).toBe(true);
		const writes = await start(page);
		await pick(page, /Typst-код.*клиента/).dblclick();
		const code = props(page).getByRole('textbox', { name: 'Typst-код' });
		await expect(code).toBeFocused();
		await expect(code).toHaveValue('#text[Блок]');
		await code.fill('#unknownVar');
		await expect(code).toHaveAttribute('aria-invalid', 'true');
		await expect(save(page)).toBeDisabled();
		await code.fill('#text[Проверено]');
		await expect(save(page)).toBeEnabled();
		await expect(code).not.toHaveAttribute('aria-invalid', 'true');
		expect(writes).toEqual([]);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual(['PUT']);
		expect((await fetchTemplate(request, kind)).template.blocks[0]!.body).toEqual({
			type: 'typst_code',
			code: '#text[Проверено]'
		});
	});

	test('выражение на листе переживает скрытие, при пустом договоре приёма остаются все части выдачи', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		try {
			const writes = await start(page);
			await contract(page).click();
			await preview(page).getByRole('button', { name: 'Изменить подстановку' }).click();
			const field = input(page);
			await expect(field).toHaveValue('{фирма.договор_приёма}');
			await field.fill('');
			await expect(save(page)).toBeEnabled();
			await expect(field).toBeFocused();
			await field.pressSequentially('{Фирма.Договор_Выдачи}');
			await save(page).click();
			await expect(save(page)).toBeHidden();
			expect(writes).toEqual(['PUT']);
			const template = (await fetchTemplate(request, kind)).template;
			expect(
				template.blocks.filter((b) => b.print?.terms).map((b) => b.print!.terms!.group)
			).toEqual(['issue', 'issue', 'issue']);
			await setTerms(request, 'intake', '', false);
			await page.reload();
			await expect(pick(page, /Условия обслуживания.*клиента/)).toBeVisible();
			await expect(pick(page, /С комплектацией.*клиента/)).toBeVisible();
			await pick(page, /Договор_Выдачи.*клиента/).press('Enter');
			await expect(input(page)).toHaveValue(before.issue_terms);
			await input(page).press('Escape');
		} finally {
			await setTerms(request, 'intake', before.intake_terms, before.intake_terms_formatted);
		}
	});

	test('в ячейке с двумя договорами доступна только явная правка выбранной группы', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		const initial = await fetchTemplate(request, kind);
		const first = uniq('Общие при приёме');
		const second = uniq('Общие при выдаче');
		const source = 'Приём {ФиРма.ДоГоВоР_ПРИЕМА}\nВыдача {фирма.договор_выдачи}';
		try {
			await setTerms(request, 'intake', first, true);
			await setTerms(request, 'issue', second, false);
			const template = {
				...initial.template,
				blocks: [
					{
						copies: 'both',
						body: {
							type: 'fields',
							grid: true,
							rows: [{ label: 'Договоры', value: source, hide_if_empty: false, bold: false }]
						}
					},
					{ copies: 'both', body: { type: 'typst_code', code: '#text[Блок]' } }
				]
			};
			expect(
				(await request.put(endpoint, { data: { template, version: initial.version } })).ok()
			).toBe(true);
			const drafts: TermsDraft[] = [];
			page.on('request', (r) => {
				if (r.url().endsWith('/preview')) {
					const draft = (r.postDataJSON() as { terms_draft?: TermsDraft }).terms_draft;
					if (draft) drafts.push(draft);
				}
			});
			const writes = await start(page);
			const target = pick(page, /Значение.*Договоры.*клиента/);
			await target.press('Enter');
			await expect(input(page)).toHaveValue(source);
			await expect(
				preview(page).getByRole('button', { name: /Изменить общий договор/ })
			).toHaveCount(2);
			await input(page).press('Escape');
			expect(drafts).toEqual([]);
			await target.click();
			await preview(page)
				.getByRole('button', { name: /Изменить общий договор.*выдачи/ })
				.click();
			const field = props(page).getByRole('textbox', { name: 'Условия выдачи', exact: true });
			await expect(field).toHaveValue(second);
			await expect(page.getByText(/Свой код Typst.*договор/)).toBeVisible();
			const next = uniq('Новый текст');
			await field.fill(next);
			await props(page)
				.getByRole('switch', { name: /Условия выдачи с нумерацией/ })
				.click();
			await expect(save(page)).toBeEnabled();
			expect(drafts.at(-1)).toEqual({ group: 'issue', value: { text: next, formatted: true } });
			expect(drafts.every((d) => d.group === 'issue')).toBe(true);
			expect(writes).toEqual([]);
			await save(page).click();
			await expect(save(page)).toBeHidden();
			await expect(target).toBeVisible();
			expect(writes).toEqual(['PATCH']);
			const after = await settings(request);
			expect(after.intake_terms).toBe(first);
			expect(after.issue_terms).toBe(next);
			expect(after.issue_terms_formatted).toBe(true);
			expect((await fetchTemplate(request, kind)).template).toEqual(template);
		} finally {
			await setTerms(request, 'intake', before.intake_terms, before.intake_terms_formatted);
			await setTerms(request, 'issue', before.issue_terms, before.issue_terms_formatted);
		}
	});

	test('после пропавшего ответа PATCH возврат многострочного договора требует сравнения', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		try {
			const original = '  <p>Первые</p>\r\nВторые\r\n';
			await setTerms(request, 'intake', original, false);
			const writes = await start(page);
			await contract(page).press('Enter');
			const field = input(page);
			await expect(field).toHaveValue(original.replaceAll('\r', ''));
			const mine = uniq('Новые') + '\n2. Вторая строка';
			await field.fill(mine);
			let lost = false;
			await page.route('**/api/v1/settings', async (route) => {
				if (lost || route.request().method() !== 'PATCH') return route.continue();
				lost = true;
				expect((await route.fetch()).ok()).toBe(true);
				await route.abort('failed');
			});
			await save(page).click();
			await expect.poll(async () => (await settings(request)).intake_terms).toBe(mine);
			await expect(save(page)).toBeEnabled();
			await expect(field).toHaveValue(mine);
			await field.fill(original.replaceAll('\r', ''));
			await save(page).click();
			const compare = page.getByRole('button', { name: 'Сравнить версии' });
			await compare.click();
			const dialog = page.getByRole('dialog', { name: 'Сравнить версии' });
			await expect(dialog.getByRole('textbox', { name: 'Сохранено в мастерской' })).toHaveValue(
				mine
			);
			await dialog.getByRole('button', { name: 'Остаться' }).press('Escape');
			await expect(field).toHaveValue(original.replaceAll('\r', ''));
			await compare.click();
			await dialog.getByRole('button', { name: 'Оставить моё' }).click();
			await save(page).click();
			await expect(save(page)).toBeHidden();
			expect(writes).toEqual(['PATCH', 'PATCH', 'PATCH']);
			expect((await settings(request)).intake_terms).toBe(original);
		} finally {
			await setTerms(request, 'intake', before.intake_terms, before.intake_terms_formatted);
		}
	});

	test('значение из заказа не попадает в поле, экспорт и повтор после сбоя PUT', async ({
		page,
		request
	}) => {
		const client = uniq('Образцов');
		const order = await createOrder(request, { clientName: client });
		const writes = await start(page);
		const combo = page.getByRole('combobox', { name: 'Заказ для примера' });
		const rendered = page.waitForRequest(
			(r) => r.url().endsWith('/preview') && r.postDataJSON().order_id === order.id
		);
		await combo.fill(client);
		await page.getByRole('option', { name: new RegExp('№ ' + order.id + '\\b') }).click();
		await rendered;
		await pick(page, /Значение.*Клиент.*клиента/).dblclick();
		const field = input(page);
		await expect(field).toHaveValue('{клиент.фио}');
		await expect(preview(page).getByRole('img', { name: 'Результат подстановки' })).toBeVisible();
		const value = 'Получатель {клиент.фио}';
		await field.fill(value);
		await page.route('**' + endpoint, (r) => r.abort('failed'), { times: 1 });
		await save(page).click();
		await expect(save(page)).toBeEnabled();
		await expect(field).toHaveValue(value);
		await save(page).click();
		await expect(save(page)).toBeHidden();
		expect(writes).toEqual(['PUT', 'PUT']);
		const stored = (await fetchTemplate(request, kind)).template;
		expect(JSON.stringify(stored)).toContain(value);
		expect(JSON.stringify(stored)).not.toContain(client);
		const file = await request.get(endpoint + '/file');
		expect(file.ok()).toBe(true);
		expect(await file.text()).not.toContain(client);
		expect(decodeURIComponent(page.url())).not.toContain(client);
		expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(client);
	});
	test('после 403 в предпросмотре договора повтор доступен целиком после проверки прав', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		const writes = await start(page);
		await contract(page).press('Enter');
		await expect(save(page)).toBeEnabled();
		const mine = before.intake_terms + '\n' + uniq('Дополнение');
		await page.route('**/api/v1/auth/me', (route) => route.abort(), { times: 1 });
		await page.route(
			'**/preview',
			(route) =>
				route.fulfill({
					status: 403,
					json: { code: 'forbidden', message: 'Нет права на изменение настроек', fields: [] }
				}),
			{ times: 1 }
		);
		await input(page).fill(mine);
		const copy = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
		await expect(copy).toHaveValue(mine);
		await expect(copy).not.toBeEditable();
		await expect(save(page)).toBeDisabled();
		const retry = preview(page).getByRole('button', { name: 'Повторить', exact: true });
		const access = page.getByRole('button', { name: 'Проверить права' });
		await expect(access).toBeEnabled();
		await expect.soft(retry).toBeDisabled({ timeout: 500 });
		await access.click();
		await expect(access).toBeHidden();
		await expect(retry).toBeEnabled();
		await expect(retry).toBeInViewport({ ratio: 0.99 });
		await retry.click();
		await expect(save(page)).toBeEnabled();
		await expect(input(page)).toHaveValue(mine);
		await input(page).press('Escape');
		expect(writes).toEqual([]);
	});
	test('узкое окно и последний лист не теряют каретку договора и правой подписи при смене картинки', async ({
		page,
		request
	}) => {
		const client = uniq('Образцов');
		const order = await createOrder(request, {
			clientName: client,
			malfunction: 'Неисправность '.repeat(450)
		});
		await page.setViewportSize({ width: 360, height: 720 });
		const writes = await start(page);
		const combo = page.getByRole('combobox', { name: 'Заказ для примера' });
		const rendered = page.waitForRequest(
			(r) => r.url().endsWith('/preview') && r.postDataJSON().order_id === order.id
		);
		await combo.fill(client);
		await page.getByRole('option', { name: new RegExp('№ ' + order.id + '\\b') }).click();
		await rendered;
		await preview(page).getByRole('combobox', { name: 'Масштаб' }).click();
		await page.getByRole('option', { name: '150 %', exact: true }).click();
		const right = pick(page, /Подпись справа.*клиента/);
		await right.press('Enter');
		const field = input(page);
		await expect(field).toBeFocused();
		await expect(field).toHaveValue('Подпись исполнителя');
		await expect(field).toBeInViewport({ ratio: 0.98 });
		await field.fill('Ответственный');
		await expect(save(page)).toBeEnabled();
		await expect(field).toBeInViewport({ ratio: 0.98 });
		await field.press('Escape');
		await contract(page).press('Enter');
		await expect(field).toBeFocused();
		await expect(preview(page).getByRole('figure').nth(1)).toBeVisible();
		const before = await field.inputValue();
		await field.evaluate((el) => {
			const input = el as HTMLTextAreaElement;
			input.setSelectionRange(input.value.length, input.value.length);
		});
		await field.press('Enter');
		await field.pressSequentially('Конец');
		await expect(save(page)).toBeEnabled();
		await expect(field).toBeFocused();
		await expect(field).toHaveValue(before + '\nКонец');
		await expect(field).toBeInViewport({ ratio: 0.96 });
		const end = await field.evaluate((el) => {
			const input = el as HTMLTextAreaElement;
			return {
				origin: input.selectionStart,
				below: input.scrollHeight - input.scrollTop - input.clientHeight
			};
		});
		expect(end.origin).toBe(before.length + 6);
		expect(end.below).toBeLessThan(12);
		expect(
			await page.getByRole('main').evaluate((el) => el.scrollWidth - el.clientWidth)
		).toBeLessThanOrEqual(1);
		await field.press('Escape');
		expect(writes).toEqual([]);
	});

	test('после 403 в предпросмотре оформление не подменяет исходник с листа', async ({ page }) => {
		const writes = await start(page);
		await heading(page).press('Enter');
		const mine = uniq('Номер') + ' {заказ.номер}';
		await input(page).fill(mine);
		await expect(save(page)).toBeEnabled();
		await page.getByRole('button', { name: 'Свойства', exact: true }).click();
		await page.route('**/api/v1/auth/me', (route) => route.abort(), { times: 1 });
		await page.route(
			'**/preview',
			(route) =>
				route.fulfill({
					status: 403,
					json: { code: 'forbidden', message: 'Нет права', fields: [] }
				}),
			{ times: 1 }
		);
		await props(page).getByRole('switch', { name: 'Жирный' }).click();
		const recovery = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
		await expect(recovery).toHaveValue(mine);
		await expect(recovery).not.toBeEditable();
		await page.getByRole('button', { name: 'Проверить права' }).click();
		await preview(page).getByRole('button', { name: 'Повторить', exact: true }).click();
		await expect(input(page)).toHaveValue(mine);
		await input(page).press('Escape');
		await expect(recovery).toBeHidden();
		expect(writes).toEqual([]);
	});

	test('переход к договору из изменённого выражения ждёт актуального списка бланков', async ({
		page,
		request
	}) => {
		const before = await settings(request);
		const writes = await start(page);
		await heading(page).press('Enter');
		const expression = 'См. {фирма.договор_выдачи}';
		await input(page).fill(expression);
		await expect(save(page)).toBeEnabled();
		await preview(page)
			.getByRole('button', { name: /Изменить общий договор.*выдачи/ })
			.click();
		const question = page.getByRole('dialog', { name: 'Сохранить правку листа?' });
		const gate = Promise.withResolvers<void>();
		const path = '**/api/v1/document-terms';
		await page.route(
			path,
			async (route) => {
				await gate.promise;
				await route.continue();
			},
			{ times: 1 }
		);
		try {
			const pending = page.waitForRequest(path);
			await question.getByRole('button', { name: 'Сохранить', exact: true }).click();
			await pending;
			await expect(question).toBeHidden();
			await expect(save(page)).toBeDisabled();
			expect(writes).toEqual(['PUT']);
		} finally {
			gate.resolve();
		}
		const field = props(page).getByRole('textbox', { name: 'Условия выдачи', exact: true });
		await expect(field).toBeFocused();
		await expect(field).toHaveValue(before.issue_terms);
		await expect(page.getByText(/Текст подставляется в .*«Акт приёма»/)).toBeVisible();
		await field.press('Escape');
		expect(writes).toEqual(['PUT']);
		expect(textsOf((await fetchTemplate(request, kind)).template)).toContain(expression);
	});

	test.describe('сохранность правки', () => {
		test('Esc закрывает поверх листа карточку заказа и не прерывает ввод IME', async ({
			page,
			request
		}) => {
			const order = await createOrder(request, { model: uniq('Панель') });
			const writes = await start(page);
			await heading(page).press('Enter');
			const field = input(page);
			const mine = uniq('Надпись');
			await field.fill(mine);
			await expect(save(page)).toBeEnabled();
			for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
				await field.dispatchEvent('keydown', { key: 'Escape', ...composing });
				await expect(field).toHaveValue(mine);
			}
			await page.keyboard.press((await mod(page)) + '+KeyF');
			const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
			await palette.getByRole('combobox').fill(String(order.id));
			await expect(palette.getByRole('option').first()).toContainText('№ ' + order.id);
			await page.keyboard.press('Enter');
			await expect(palette).toBeHidden();
			const panel = orderPanel(page, order.id);
			await expect(panel).toBeVisible();
			await panel.press('Escape');
			await expect(panel).toBeHidden();
			await expect(field).toHaveValue(mine);
			await field.press('Escape');
			await expect(save(page)).toBeHidden();
			expect(writes).toEqual([]);
		});

		for (const inline of [false, true])
			test(
				'при наборе ссылки оформление сохраняет три связи ' + (inline ? 'на листе' : 'в свойствах'),
				async ({ page, request }) => {
					const writes = await start(page);
					await contract(page).click();
					if (inline)
						await preview(page).getByRole('button', { name: 'Изменить подстановку' }).click();
					await page.getByRole('button', { name: 'Свойства', exact: true }).click();
					const field = inline
						? input(page)
						: props(page).getByRole('textbox', { name: 'Текст', exact: true });
					await field.fill('{фирма.');
					if (inline) await expect(save(page)).toBeEnabled();
					else await expect.poll(() => writes.length).toBe(1);
					await props(page).getByRole('switch', { name: 'Жирный', exact: true }).click();
					if (inline) await expect(save(page)).toBeEnabled();
					else await expect.poll(() => writes.length).toBe(2);
					await field.press('End');
					await field.pressSequentially('договор_выдачи}');
					if (inline) {
						await expect(save(page)).toBeEnabled();
						expect(writes).toEqual([]);
						await save(page).click();
						await expect(save(page)).toBeHidden();
						expect(writes).toEqual(['PUT']);
					} else await expect.poll(() => writes.length).toBe(3);
					const { template } = await fetchTemplate(request, kind);
					expect(
						template.blocks.filter((b) => b.print?.terms).map((b) => b.print!.terms!.group)
					).toEqual(['issue', 'issue', 'issue']);
				}
			);

		for (const mode of ['исходно без отступов', 'пустые настройки', 'явный ноль'] as const)
			test(
				'обратная правка не перемещает клиентскую копию и не делает PUT · ' + mode,
				async ({ page, request }) => {
					const current = await fetchTemplate(request, kind);
					const template = current.presets.find((p) => p.name === 'Как в MyWork 2')!.template;
					const block = template.blocks.find((b) => b.body.type === 'text' && !b.print)!;
					if (block.body.type !== 'text') throw new Error('В образце нет заголовка');
					block.body.text = 'Проба отступов';
					if (mode !== 'исходно без отступов') block.print = { band: false, keep_next: false };
					if (mode === 'явный ноль')
						Object.assign(block.print!, { left_mm: 0, right_mm: 0, before_mm: 0 });
					expect(
						(await request.put(endpoint, { data: { template, version: current.version } })).ok()
					).toBe(true);
					const before = await fetchTemplate(request, kind);
					const writes = await start(page);
					const service = pick(page, /Текст · Проба отступов.*сервиса/);
					const client = pick(page, /Текст · Проба отступов.*клиента/);
					const x = () =>
						client.evaluate(
							(el) =>
								el.getBoundingClientRect().left - el.closest('figure')!.getBoundingClientRect().left
						);
					const left = await x();
					if (mode === 'исходно без отступов') {
						await service.press('Enter');
						await page.getByRole('button', { name: 'Свойства', exact: true }).click();
						const field = props(page).getByRole('textbox', { name: 'Отступ перед блоком, мм' });
						await field.fill('2,5');
						await expect(save(page)).toBeEnabled();
						await field.fill('');
						await field.blur();
						await expect(save(page)).toBeEnabled();
						await page.getByRole('button', { name: 'Свойства', exact: true }).click();
					} else {
						await service.click();
						await page.keyboard.press('ArrowDown');
						await expect(save(page)).toBeEnabled();
						await page.keyboard.press('ArrowUp');
						await expect(save(page)).toBeEnabled();
					}
					await save(page).click();
					await expect(save(page)).toBeHidden();
					await expect.poll(x).toBeCloseTo(left, 1);
					expect(writes).toEqual([]);
					expect(await fetchTemplate(request, kind)).toEqual(before);
				}
			);

		for (const inline of [true, false])
			test(
				'название строки и подпись сохраняют переносы ' + (inline ? 'на листе' : 'в свойствах'),
				async ({ page, request }) => {
					const { template, version } = await fetchTemplate(request, kind);
					const label = 'Название\nстроки';
					const right = 'Подпись\r\nисполнителя';
					template.blocks = [
						{
							copies: 'both',
							body: {
								type: 'fields',
								grid: true,
								rows: [{ label, value: 'Описание', hide_if_empty: false, bold: false }]
							}
						},
						{ copies: 'both', body: { type: 'signatures', left: 'Заказчик', right } }
					];
					expect((await request.put(endpoint, { data: { template, version } })).ok()).toBe(true);
					const writes = await start(page);
					for (const [region, name, source] of [
						[/Название · Строка 1.*клиента/, 'Название', label],
						[/Подпись справа.*клиента/, 'Справа', right.replaceAll('\r', '')]
					] as const) {
						await pick(page, region).press('Enter');
						await expect(input(page)).toBeFocused();
						if (!inline && !(await props(page).isVisible()))
							await page.getByRole('button', { name: 'Свойства', exact: true }).click();
						const field = inline
							? input(page)
							: props(page).getByRole('textbox', { name, exact: true });
						await field.focus();
						expect.soft(await field.inputValue()).toBe(source);
						await field.press('End');
						await field.evaluate((el) => {
							const node = el as HTMLTextAreaElement;
							node.setSelectionRange(node.value.length, node.value.length);
						});
						await page.keyboard.insertText('!');
						await field.press('Enter');
						await page.keyboard.insertText('Конец');
						await expect(save(page)).toBeEnabled();
						await expect(field).toBeFocused();
						await save(page).click();
						await expect(save(page)).toBeHidden();
					}
					const blocks = (await fetchTemplate(request, kind)).template.blocks;
					expect(blocks[0]!.body).toMatchObject({ rows: [{ label: label + '!\nКонец' }] });
					expect(blocks[1]!.body).toMatchObject({ right: 'Подпись\nисполнителя!\nКонец' });
					expect(writes).toEqual(['PUT', 'PUT']);
				}
			);

		for (const second of ['Новая подпись', ''])
			test(
				'403 оставляет доступными обе правки подписи · ' + (second ? 'текст' : 'очистка'),
				async ({ page }) => {
					const writes = await start(page);
					await pick(page, /Подпись слева.*клиента/).press('Enter');
					const first = uniq('Заказчик') + ' {клиент.фио}';
					await input(page).fill(first);
					await page.getByRole('button', { name: 'Свойства', exact: true }).click();
					await props(page).getByRole('textbox', { name: 'Справа', exact: true }).fill(second);
					await page.route('**/api/v1/auth/me', (r) => r.abort(), { times: 1 });
					await page.route(
						'**' + endpoint,
						(r) =>
							r.fulfill({
								status: 403,
								json: { code: 'forbidden', message: 'Нет права', fields: [] }
							}),
						{ times: 1 }
					);
					await save(page).click();
					const copy = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
					await expect(copy).toBeVisible();
					await expect(copy).not.toBeEditable();
					await copy.focus();
					await expect(copy).toBeFocused();
					expect(await copy.inputValue()).toContain(first);
					if (second) expect(await copy.inputValue()).toContain(second);
					await copy.press('Escape');
					await expect(copy).toBeVisible();
					await page.getByRole('button', { name: 'Проверить права' }).click();
					await expect(input(page)).toHaveValue(first);
					await input(page).press('Escape');
					expect(writes).toEqual(['PUT']);
				}
			);

		test('403 при автосохранении сохраняет для копирования оба поля обычных свойств', async ({
			page,
			request
		}) => {
			const writes = await start(page);
			await pick(page, /Подпись слева.*клиента/).click();
			await page.getByRole('button', { name: 'Свойства', exact: true }).click();
			const left = props(page).getByRole('textbox', { name: 'Слева', exact: true });
			const right = props(page).getByRole('textbox', { name: 'Справа', exact: true });
			await expect(save(page)).toBeHidden();
			await page.route('**/api/v1/auth/me', (r) => r.abort(), { times: 1 });
			await page.route(
				'**' + endpoint,
				(r) =>
					r.fulfill({
						status: 403,
						json: { code: 'forbidden', message: 'Нет права', fields: [] }
					}),
				{ times: 1 }
			);
			const first = uniq('Заказчик') + ' {клиент.фио}';
			const second = uniq('Исполнитель');
			await left.fill(first);
			await right.fill(second);
			const copy = page.getByRole('textbox', { name: 'Ваш ввод для копирования' });
			await expect(copy).toHaveValue(first + '\n' + second);
			await expect(copy).not.toBeEditable();
			await copy.focus();
			await expect(copy).toBeFocused();
			await page.getByRole('button', { name: 'Проверить права' }).click();
			await expect(copy).toBeHidden();
			await expect(left).toHaveValue(first);
			await expect(right).toHaveValue(second);
			expect(writes).toEqual(['PUT']);
			await page
				.getByRole('button', { name: 'Повторить', exact: true })
				.filter({ hasText: 'Повторить' })
				.click();
			await expect
				.poll(
					async () =>
						(await fetchTemplate(request, kind)).template.blocks.find(
							(b) => b.body.type === 'signatures'
						)?.body
				)
				.toMatchObject({ left: first, right: second });
			expect(writes).toEqual(['PUT', 'PUT']);
		});
	});
});

test.describe('обмен файлами на листе', () => {
	const kind = 'intake_act';
	const endpoint = '/api/v1/document-templates/' + kind + '/file';
	const code = (page: Page) =>
		page.getByRole('figure').getByRole('button', { name: /Штрихкод.*сервиса/ });
	const cancel = (page: Page) => page.getByRole('button', { name: /Отменить открытие/ });

	test.beforeEach(async ({ page }) => {
		await page.goto('/templates/' + kind);
		await expect(code(page)).toBeVisible();
	});

	// Задерживаем ответ реального сервера, не подменяя проверку содержимого файла.
	async function holdResponse(page: Page, method: 'GET' | 'POST') {
		const ready = Promise.withResolvers<void>();
		const release = Promise.withResolvers<void>();
		await page.route('**' + endpoint, async (route) => {
			if (route.request().method() !== method) return route.continue();
			const response = await route.fetch();
			await expect(response).toBeOK();
			ready.resolve();
			await release.promise;
			await route.fulfill({ response });
		});
		return {
			ready: ready.promise,
			async finish() {
				release.resolve();
				await page.unrouteAll({ behavior: 'wait' });
			}
		};
	}

	test('выбор соседнего блока во время скачивания не теряет файл', async ({ page, request }) => {
		const before = await fetchTemplate(request, kind);
		const pending = await holdResponse(page, 'GET');
		const files: string[] = [];
		page.on('download', async (file) => files.push(await file.path()));
		try {
			await fileMenu(page, 'Сохранить в файл…');
			await pending.ready;
			await code(page).click();
			await expect(code(page)).toHaveAttribute('aria-pressed', 'true');
			expect(files).toEqual([]);
		} finally {
			await pending.finish();
		}
		await expect.poll(() => files.length).toBe(1);
		const received = JSON.parse(await readFile(files[0]!, 'utf8')) as TemplateFile;
		expect(received.template).toEqual(before.template);
		expect(await fetchTemplate(request, kind)).toEqual(before);
	});

	for (const menu of [false, true]) {
		test(
			'Esc во время разбора файла · ' + (menu ? 'сначала меню' : 'отмена открытия'),
			async ({ page, request }) => {
				const before = await fetchTemplate(request, kind);
				const file = await request.get(endpoint);
				const pending = await holdResponse(page, 'POST');
				try {
					await pickFile(page, await file.body());
					await pending.ready;
					if (menu) {
						await page.getByRole('button', { name: 'Файл', exact: true }).click();
						await expect(page.getByRole('menuitem', { name: 'Загрузить из файла…' })).toBeVisible();
					}
					await page.keyboard.press('Escape');
					if (menu) await expect(page.getByRole('menu')).toBeHidden();
				} finally {
					await pending.finish();
				}
				const draft = page.getByText('Черновик из файла', { exact: true });
				if (menu) {
					await expect(draft).toBeVisible();
					await page.keyboard.press('Escape');
				} else {
					// Следующий ввод адресован исходному листу. Отменённый файл не должен его блокировать.
					await code(page).click();
					await page.keyboard.press('ArrowLeft');
					await expect(page.getByText('Черновик', { exact: true })).toBeVisible();
					await page.keyboard.press('Escape');
				}
				await expect(draft).toBeHidden();
				await expect(cancel(page)).toBeHidden();
				expect(await fetchTemplate(request, kind)).toEqual(before);
			}
		);
	}

	test('Esc при чтении файла не даёт начать разбор и не мешает второй попытке', async ({
		page,
		request
	}) => {
		const before = await fetchTemplate(request, kind);
		const file = await (await request.get(endpoint)).body();
		const reading = Promise.withResolvers<void>();
		const release = Promise.withResolvers<void>();
		await page.exposeFunction('holdRead', async () => {
			reading.resolve();
			await release.promise;
		});
		await page.evaluate(() => {
			const read = File.prototype.text;
			File.prototype.text = async function () {
				File.prototype.text = read;
				const text = await read.call(this);
				await (window as unknown as { holdRead(): Promise<void> }).holdRead();
				return text;
			};
		});
		const posts: string[] = [];
		page.on('request', (req) => {
			if (req.method() === 'POST' && req.url().endsWith(endpoint)) posts.push(req.url());
		});
		try {
			await pickFile(page, file);
			await reading.promise;
			await expect(cancel(page)).toBeVisible();
			await page.keyboard.press('Escape');
			await expect(cancel(page)).toBeHidden();
		} finally {
			release.resolve();
		}
		await pickFile(page, file);
		await expect(page.getByText('Черновик из файла')).toBeVisible();
		await page.keyboard.press('Escape');
		expect(posts).toHaveLength(1);
		expect(await fetchTemplate(request, kind)).toEqual(before);
	});
});
