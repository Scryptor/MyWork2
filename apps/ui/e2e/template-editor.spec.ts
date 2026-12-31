import {
	expect,
	type APIRequestContext,
	type Locator,
	type Page,
	type PlaywrightWorkerArgs,
	type TestInfo
} from '@playwright/test';
import { readFile } from 'node:fs/promises';
import type { TemplateFile } from '$api/TemplateFile';
import type { Block } from '$api/Block';
import type { DocumentKind } from '$api/DocumentKind';
import type { DocumentTemplate } from '$api/DocumentTemplate';
import type { LoginResponse } from '$api/LoginResponse';
import type { Role } from '$api/Role';
import type { Template } from '$api/Template';
import type { User } from '$api/User';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD, createOrder, uniq } from './support/api';
import { signIn } from './support/ui';
import {
	addBlock,
	allBlocks,
	blocks,
	fetchTemplate,
	fileMenu,
	openPanels,
	pickFile,
	previewTimeout,
	props,
	restoreStandard,
	templateTest,
	textsOf
} from './support/templates';

const test = templateTest('templates');

const KINDS: Record<string, { kind: DocumentKind; name: string }> = {
	chromium: { kind: 'warranty_intake_act', name: 'Акт приёма по гарантии' },
	webkit: { kind: 'warranty_issue_act', name: 'Акт выдачи после гарантии' }
};
const documentOf = (info: TestInfo) => KINDS[info.project.name] ?? KINDS.chromium!;

/** A row of the list of blocks: its button is named as the row reads, «Текст · …». */
const item = (page: Page, label: string) =>
	blocks(page).getByRole('button', { name: label, exact: true });

async function openEditor(page: Page, info: TestInfo) {
	const { kind } = documentOf(info);
	await page.goto(`/templates/${kind}`);
	await openPanels(page);
	await expect(blocks(page).getByRole('button', { name: 'Страница', exact: true })).toBeVisible();
}

async function compareTemplates(page: Page) {
	await page.getByRole('button', { name: 'Сравнить версии' }).click();
	const dialog = page.getByRole('dialog', { name: 'Сравнить версии' });
	// При появлении каждого листа меняются высота диалога и положение его кнопок.
	const previews = dialog.getByRole('img', { name: /^Страница 1 из/ });
	await expect(previews).toHaveCount(2, { timeout: previewTimeout });
	return dialog;
}

async function chooseVersion(page: Page, decision: string) {
	const dialog = await compareTemplates(page);
	await dialog.getByRole('button', { name: decision, exact: true }).click();
	await expect(dialog).toBeHidden();
}

/** A choice of a segmented control. */
async function choose(radio: Locator) {
	await radio.click();
	await expect(radio).toBeChecked();
}

/** «Добавить блок» → «Текст», with `text` typed into it. */
async function addText(page: Page, text: string) {
	await addBlock(page, 'Текст');
	const field = page
		.getByRole('region', { name: 'Свойства' })
		.getByRole('textbox', { name: 'Текст', exact: true });
	await expect(field).toBeEditable();
	await field.fill(text);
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

	test('свой значок QR в акте сохраняется как PNG и меняет лист после замены и удаления', async ({
		page,
		request
	}, info) => {
		const { kind } = documentOf(info);
		const current = await fetchTemplate(request, kind);
		const link = `https://example.test/${uniq('qr')}`;
		const qr: Block = {
			copies: 'both',
			body: { type: 'qr', link, size_mm: 28, caption: '', align: 'center' }
		};
		const saved = await request.put(`/api/v1/document-templates/${kind}`, {
			data: { template: { ...current.standard, blocks: [qr] }, version: current.version }
		});
		expect(saved.status(), await saved.text()).toBe(200);
		const stored = async () => {
			const body = (await fetchTemplate(request, kind)).template.blocks[0]!.body;
			expect(body).toMatchObject({ type: 'qr', link });
			return body.type === 'qr' ? (body.qr_icon ?? '') : '';
		};
		await openEditor(page, info);
		const select = blocks(page).getByRole('button', { name: /^QR-код/ });
		await select.click();
		const presets = props(page).getByRole('radiogroup', { name: 'Значок QR-кода' }).locator('img');
		await expect(presets).toHaveCount(6);
		await presets.evaluateAll((images) =>
			Promise.all(images.map((img) => (img as HTMLImageElement).decode()))
		);
		const image = page
			.getByRole('region', { name: 'Превью' })
			.getByRole('img', { name: /^Страница 1 из/ });
		await expect(image).toBeVisible({ timeout: previewTimeout });
		const plain = await image.getAttribute('src');
		const input = props(page).getByLabel('Файл значка QR-кода');
		const custom = props(page).getByRole('radio', { name: 'Свой значок' });
		const files = await page.evaluate(() => {
			const canvas = document.createElement('canvas');
			canvas.width = 80;
			canvas.height = 160;
			const transparent = canvas.toDataURL().split(',')[1]!;
			canvas.getContext('2d')!.fillRect(0, 0, 80, 160);
			return { transparent, jpeg: canvas.toDataURL('image/jpeg').split(',')[1]! };
		});
		const picker = page.waitForEvent('filechooser');
		await props(page).getByRole('button', { name: 'Загрузить свой значок' }).click();
		await (
			await picker
		).setFiles({
			name: 'mark.jpg',
			mimeType: 'image/jpeg',
			buffer: Buffer.from(files.jpeg, 'base64')
		});
		await expect(custom).toBeChecked();
		await expect(image).not.toHaveAttribute('src', plain!, { timeout: previewTimeout });
		await expect.poll(stored).toMatch(/^png:iVBOR/);
		const first = await stored();
		const png = Buffer.from(first.slice(4), 'base64');
		expect(png.length).toBeLessThanOrEqual(48 * 1024);
		expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([48, 96]);
		await input.setInputFiles({
			name: 'empty.png',
			mimeType: 'image/png',
			buffer: Buffer.from(files.transparent, 'base64')
		});
		await expect(props(page).getByRole('alert')).toContainText('На белом фоне рисунок не виден');
		await expect(custom).toBeChecked();
		expect(await stored()).toBe(first);

		// Однотонный WebP 140 × 70. Не все движки умеют создавать WebP через canvas.
		await input.setInputFiles({
			name: 'wide.webp',
			mimeType: 'image/webp',
			buffer: Buffer.from('UklGRiQAAABXRUJQVlA4TBcAAAAvi0ARAAdQoAIVqP9hABLC//1SRP9TdQA=', 'base64')
		});
		await expect.poll(stored).not.toBe(first);
		const wide = Buffer.from((await stored()).slice(4), 'base64');
		expect([wide.readUInt32BE(16), wide.readUInt32BE(20)]).toEqual([96, 48]);
		await page.reload();
		await openPanels(page);
		await select.click();
		await expect(custom).toBeChecked();
		await expect(image).toBeVisible({ timeout: previewTimeout });
		const marked = await image.getAttribute('src');
		await props(page).getByRole('radio', { name: 'Без значка' }).check();
		await expect.poll(stored).toBe('');
		await expect(image).not.toHaveAttribute('src', marked!, { timeout: previewTimeout });
		await expect(image).toBeVisible();
	});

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
		await expect(
			page.getByRole('navigation').getByRole('link', { name: 'Настройки' })
		).toHaveAttribute('aria-current', 'page');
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
		const dialog = await compareTemplates(page);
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
		await chooseVersion(page, 'Оставить моё');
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
		await expect(page.getByRole('button', { name: 'Сравнить версии' })).toBeVisible();
		await expect(left).toHaveValue(original);
		expect((await fetchTemplate(request, kind)).version).toBe(before.version + 1);
		await chooseVersion(page, 'Оставить моё');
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
				await chooseVersion(page, 'Оставить моё');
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

		// После отмены черновика выбор найденного заказа уже меняет образец.
		const rendered = page.waitForResponse(
			(r) => r.url().endsWith('/preview') && r.request().postDataJSON().order_id === order.id
		);
		const selected = new RegExp('№ ' + order.id + '\\b');
		await field.fill(client);
		await page.getByRole('option', { name: selected }).click();
		expect((await rendered).ok()).toBe(true);
		await expect(field).toHaveValue(selected);
		const preview = page.getByRole('region', { name: 'Превью' });
		await expect(preview.getByRole('img', { name: /^Страница 1 из \d+$/ })).toBeVisible();
		await field.fill('Пр');
		await page.getByRole('option', { name: 'Пример' }).click();
		await expect(field).toHaveValue('Пример');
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

	test('добавленный текст сохраняется после перезагрузки и сбрасывается вместе с шаблоном', async ({
		page,
		request
	}, info) => {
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
		const added = item(page, `Текст · ${mark}`);
		await expect(added).toBeVisible();
		const reset = page.getByRole('button', { name: 'Сбросить к стандартному' });
		await expect(reset).toBeEnabled();
		await reset.click();
		await expect(reset).toBeDisabled();
		await expect(added).toHaveCount(0);
		await expect.poll(async () => (await fetchTemplate(request, kind)).custom).toBe(false);
	});

	test('leaving_right_after_typing_saves_the_template_first', async ({ page, request }, info) => {
		const { kind } = documentOf(info);
		const mark = uniq('Строка');
		await openEditor(page, info);
		// Переход ждёт именно ответа на запись введённой строки.
		const saving = Promise.withResolvers<void>();
		const release = Promise.withResolvers<void>();
		await page.route(`**/api/v1/document-templates/${kind}`, async (route) => {
			const req = route.request();
			if (req.method() === 'PUT' && textsOf(req.postDataJSON().template).includes(mark)) {
				saving.resolve();
				await release.promise;
			}
			await route.continue();
		});
		try {
			await addText(page, mark);
			await page.getByRole('link', { name: 'Документы и реквизиты' }).first().click();
			await saving.promise;
			await expect(page).toHaveURL(new RegExp(`/templates/${kind}$`));
			expect(textsOf((await fetchTemplate(request, kind)).template)).not.toContain(mark);
		} finally {
			release.resolve();
		}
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
		await addBlock(page, 'Текст');
		const original = await blocks(page).getByRole('button', { pressed: true }).innerText();
		await props(page).getByRole('textbox', { name: 'Текст', exact: true }).fill(mark);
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
		await expect(item(page, original)).toBeVisible();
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
		await expect(preview.getByRole('img', { name: /^Страница 1 из \d+$/ })).toBeVisible({
			timeout: previewTimeout
		});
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
		const label = uniq('Заголовок');
		await p
			.getByRole('group', { name: 'Строка 1', exact: true })
			.getByRole('textbox', { name: 'Название', exact: true })
			.fill(label);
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
			p.getByRole('button', { name: `Вставить поле: ${label}`, exact: true })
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
			expect(
				of('fields')
					.at(-1)
					?.rows.map((field) => field.label)
			).toEqual([label, row]);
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
			await expect(page.getByRole('button', { name: 'Сравнить версии' })).toBeVisible();
			expect(versions).toEqual([before.version]);
			await chooseVersion(page, decision);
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
});

// Защиту процесса от долгого рендера проверяет mw-server/tests/render_worker.rs.
test.describe('own Typst code', () => {
	test.afterEach(({ request }, info) => restoreStandard(request, documentOf(info).kind));

	/** The code of a new «Typst-код» block. */
	const DEFAULT_CODE =
		'// Свой Typst-код: v("ключ") — значение поля, copy — экземпляр\n#v("order.number")\n';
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
	test('ошибка Typst отмечается у строки, исправленный код сохраняется в шаблоне', async ({
		page,
		request
	}, info) => {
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

		const mark = uniq('Код');
		const typed = `// Своя строка\n#text[${mark}]\n`;
		await code(page).fill(typed);
		await expect(failure(page)).toHaveCount(0);
		await expect(props(page).getByText(/^Строка \d+, знак \d+: /)).toHaveCount(0);
		await expect(code(page)).not.toHaveAttribute('aria-invalid', 'true');
		await expect(pageImage(page)).toBeVisible();
		await expect
			.poll(async () => allBlocks((await fetchTemplate(request, documentOf(info).kind)).template))
			.toContainEqual(expect.objectContaining({ body: { type: 'typst_code', code: typed } }));
		await page.reload();
		await openPanels(page);
		await item(page, `Typst-код · #text[${mark}]`).click();
		await expect(code(page)).toHaveValue(typed);
	});

	test('отмена преобразования в Typst-код возвращает выбор страницы', async ({ page }, info) => {
		await openEditor(page, info);
		const menu = blocks(page).getByRole('button', {
			name: /^Действия: Текст · Акт /
		});
		const label = (await menu.getAttribute('aria-label'))!.replace(/^Действия: /, '');
		const previous = item(page, 'Страница');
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
		await expect(props(page).getByRole('heading', { name: 'Страница', exact: true })).toBeVisible();
		await expect(item(page, label)).toBeVisible();
		await expect(previous).toHaveAttribute('aria-pressed', 'true');
	});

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
	await expect(image).toBeVisible({ timeout: previewTimeout });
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
	await expect(preview.locator('[aria-busy="true"]')).toHaveCount(0);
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
	await expect(image).toBeVisible({ timeout: previewTimeout });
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
		await expect(image).toBeVisible({ timeout: previewTimeout });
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

test.describe('обмен файлами на листе', () => {
	const kind = 'intake_act';
	const endpoint = '/api/v1/document-templates/' + kind + '/file';
	const code = (page: Page) =>
		page.getByRole('figure').getByRole('button', { name: /Штрихкод.*сервиса/ });
	const cancel = (page: Page) => page.getByRole('button', { name: /Отменить открытие/ });

	test.beforeEach(async ({ page }) => {
		await page.goto('/templates/' + kind);
		await expect(code(page)).toBeVisible({ timeout: previewTimeout });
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
