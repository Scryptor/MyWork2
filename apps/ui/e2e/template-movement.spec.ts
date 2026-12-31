import { expect, type APIRequestContext, type Locator, type Page } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import type { Block } from '$api/Block';
import type { Template } from '$api/Template';
import type { TemplateFile } from '$api/TemplateFile';
import { createOrder, uniq } from './support/api';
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
	templateTest
} from './support/templates';

const test = templateTest('templateMovement');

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
			expect(exported.format_version).toBe(8);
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

		// Отпускание мыши после Esc не должно создавать новый черновик.
		// Рамки выделения обеих копий остаются после отмены. Только у
		// временного контура жеста есть метка допустимости перемещения.
		const guides = figure(page).locator('.verdict');
		await expect(shifted(page)).toHaveCount(2);
		await drag(page, client, -9, 1);
		await expect(guides).toHaveCount(2);
		await page.keyboard.press('Escape');
		await page.mouse.up();
		await expect(guides).toHaveCount(0);
		await expect(shifted(page)).toHaveCount(2);
		await expect(save(page)).toHaveCount(0);
		expect(await position(client)).toEqual(c);
		expect(writes).toHaveLength(0);

		await drag(page, client, -5, 2);
		await expect(guides).toHaveCount(2);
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
		const textCount = (template: Template) =>
			template.blocks.filter((b) => b.body.type === 'text').length;
		expect(textCount(added)).toBe(textCount(model) + 1);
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

	test('стрелка не сдвигает прежнее выделение при захвате и движении другой цели', async ({
		page,
		request
	}) => {
		await qrTemplate(request);
		const writes = await start(page);
		const code = barcode(page);
		const target = rightQr(page);
		const before = await position(code);
		const qr = await position(target);
		for (const mode of ['захват', 'движение']) {
			await code.click();
			const move = await pressOn(page, target);
			if (mode === 'движение') await move(0, 2);
			await page.keyboard.press('ArrowLeft');
			if (mode === 'захват') await move(0, 2);
			await page.mouse.up();
			await expect(save(page)).toBeEnabled();
			expect((await position(target)).y).toBeGreaterThan(qr.y + 1.5);
			await expect(target).toHaveAttribute('aria-pressed', 'true');
			expect(await position(code)).toEqual(before);
			await page.keyboard.press('Escape');
			await expect(save(page)).toBeHidden();
			expect(await position(target)).toEqual(qr);
			expect(writes).toEqual([]);
		}
	});
	for (const mode of ['Shift', 'мышь'] as const)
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
		const before = await position(code);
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
		expect(await position(code)).toEqual(before);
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
