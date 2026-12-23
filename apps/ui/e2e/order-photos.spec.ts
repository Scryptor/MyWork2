import { expect, test, type Page } from '@playwright/test';
import type { CurrentUser } from '$api/CurrentUser';
import type { Attachment } from '$api/Attachment';
import { createOrder, TINY_PDF, tinyPng, uniq, uploadPhoto } from './support/api';
import { orderPanel as panelOf } from './support/ui';

// Photos and files of an order, in the panel and the full card, on the server of 4173 (open mode).

const gridOf = (page: Page) => page.getByRole('grid', { name: 'Заказы' });
const rowOf = (page: Page, id: number) =>
	gridOf(page)
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });
const cardOf = (page: Page) => page.getByRole('main');
const toastsOf = (page: Page) => page.getByRole('status', { name: 'Уведомления' });
const photosOf = (scope: ReturnType<Page['getByRole']>) =>
	scope.getByRole('group', { name: 'Фото', exact: true });
const dropOf = (scope: ReturnType<Page['getByRole']>) =>
	scope.getByRole('group', { name: 'Область для фото' });
const tilesOf = (scope: ReturnType<Page['getByRole']>) =>
	photosOf(scope).getByRole('button', { name: /^Открыть фото/ });

async function openPanel(page: Page, marker: string, id: number) {
	await page.goto(`/orders?q=${encodeURIComponent(marker)}&chips=all`);
	await rowOf(page, id).getByRole('gridcell').nth(3).click();
	await expect(panelOf(page, id)).toBeVisible();
	await expect(panelOf(page, id).getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
}

async function openCard(page: Page, id: number) {
	await page.goto(`/orders/${id}`);
	await expect(cardOf(page).getByRole('heading', { name: `№ ${id}`, level: 1 })).toBeVisible();
	await expect(cardOf(page).getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
}

test('в карточке только для чтения видно, что фото нет', async ({ page, request }) => {
	const order = await createOrder(request, { model: uniq('Просмотр') });
	await page.route('**/api/v1/auth/me', async (route) => {
		const response = await route.fetch();
		const me: CurrentUser = await response.json();
		await route.fulfill({
			response,
			json: { ...me, permissions: me.permissions.filter((p) => p !== 'orders_edit') }
		});
	});
	await openCard(page, order.id);
	const album = cardOf(page).getByRole('region', { name: 'Фото', exact: true });
	await expect(album.getByText('Фотографий пока нет')).toBeVisible();
	await expect(album.getByRole('button', { name: 'Добавить фото' })).toHaveCount(0);
});

const png = (name: string, seed: number) => ({
	name,
	mimeType: 'image/png',
	buffer: tinyPng(seed)
});

test('photos are added in the panel, captioned in the viewer and deleted', async ({
	page,
	request
}) => {
	const m = uniq('Ф');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	await panel.getByRole('button', { name: 'Фото', exact: true, expanded: false }).click();
	await panel.getByRole('button', { name: 'Добавить фото' }).click();
	await expect(page.getByRole('menuitem', { name: 'Снять камерой' })).toBeVisible();
	await expect(page.getByRole('menuitem', { name: 'Выбрать файлы' })).toBeVisible();
	await page.keyboard.press('Escape');
	await dropOf(panel)
		.locator('input[type=file]')
		.setInputFiles([png('a.png', 1), png('b.png', 2)]);
	await expect(tilesOf(panel)).toHaveCount(2);
	const list = await (await request.get(`/api/v1/orders/${o.id}/attachments`)).json();
	expect(list).toHaveLength(2);

	await tilesOf(panel).first().click();
	const viewer = page.getByRole('dialog', { name: 'Просмотр фото' });
	await expect(viewer).toBeVisible();
	const caption = viewer.getByRole('textbox', { name: 'Подпись' });
	await caption.fill('царапина');
	await page.setViewportSize({ width: 1920, height: 1000 });
	await expect.poll(async () => (await panel.boundingBox())?.width).toBe(1248);
	await expect(caption).toHaveValue('царапина');
	await caption.press('Enter');
	await expect
		.poll(async () => {
			const rows = (await (
				await request.get(`/api/v1/orders/${o.id}/attachments`)
			).json()) as Attachment[];
			return rows.map((r) => r.caption);
		})
		.toContain('царапина');

	await viewer.getByRole('button', { name: 'Удалить', exact: true }).click();
	await expect(toastsOf(page).getByText('Фото удалено')).toHaveCount(1);
	await page.keyboard.press('Escape');
	await expect(viewer).toBeHidden();
	await expect(tilesOf(panel)).toHaveCount(1);
});

test('фото открывается, даже если миниатюра загрузилась между нажатием и отпусканием', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Миниатюра') });
	const photo = await uploadPhoto(request, order.id, tinyPng(17));
	const release = Promise.withResolvers<void>();
	await page.route(`**/api/v1/attachments/${photo.id}/thumb`, async (route) => {
		await release.promise;
		await route.continue();
	});
	const tile = tilesOf(cardOf(page));
	try {
		await openCard(page, order.id);
		await tile.hover();
		await expect(tile.getByRole('status')).toBeVisible();
		await page.mouse.down();
	} finally {
		release.resolve();
	}
	await expect(tile.getByRole('img')).toBeVisible();
	await page.mouse.up();
	await expect(page.getByRole('dialog', { name: 'Просмотр фото' })).toBeVisible();
});

test('photos stay after a reload and the card shows files', async ({ page, request }) => {
	const o = await createOrder(request, { model: uniq('К') });
	await uploadPhoto(request, o.id, tinyPng(3), 'one.png');
	await uploadPhoto(request, o.id, tinyPng(4), 'two.png');
	await openCard(page, o.id);
	await expect(tilesOf(cardOf(page))).toHaveCount(2);
	await page.reload();
	await expect(tilesOf(cardOf(page))).toHaveCount(2);

	const files = cardOf(page).getByRole('region', { name: 'Файлы' });
	await files.locator('input[type=file]').setInputFiles({
		name: 'акт.pdf',
		mimeType: 'application/pdf',
		buffer: TINY_PDF
	});
	const row = files.getByRole('listitem').filter({ hasText: 'акт.pdf' });
	await expect(row).toBeVisible();
	const download = page.waitForEvent('download');
	await row.getByRole('button', { name: /^Скачать/ }).click();
	const d = await download;
	expect(d.suggestedFilename()).toBe('акт.pdf');
	const path = await d.path();
	const { readFile } = await import('node:fs/promises');
	expect((await readFile(path)).equals(TINY_PDF)).toBe(true);
});

test('a file of the old program that is gone from the server says so', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('Л') });
	const legacy: Attachment = {
		id: 987654,
		order_id: o.id,
		client_id: null,
		stock_item_id: null,
		kind: 'file',
		name: 'старый.doc',
		caption: '',
		content_type: 'application/msword',
		size: 1024,
		width: null,
		height: null,
		legacy: true,
		missing: true,
		created_at: '2020-01-01T10:00:00'
	};
	await page.route(`**/api/v1/orders/${o.id}/attachments`, (route) =>
		route.request().method() === 'GET' ? route.fulfill({ json: [legacy] }) : route.fallback()
	);
	await openCard(page, o.id);
	const files = cardOf(page).getByRole('region', { name: 'Файлы' });
	await expect(files.getByText('старый.doc')).toBeVisible();
	await expect(files.getByText('Файл не найден')).toBeVisible();
});

test('the camera adds a photo', async ({ page, request, browserName }) => {
	test.skip(browserName !== 'chromium', 'no fake camera in WebKit');
	const m = uniq('Ц');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	await panel.getByRole('button', { name: 'Фото', exact: true, expanded: false }).click();
	await panel.getByRole('button', { name: 'Добавить фото' }).click();
	await page.getByRole('menuitem', { name: 'Снять камерой' }).click();
	const dialog = page.getByRole('dialog', { name: 'Камера' });
	await expect(dialog).toBeVisible();
	await expect
		.poll(() => dialog.locator('video').evaluate((v: HTMLVideoElement) => v.readyState >= 2))
		.toBe(true);
	await dialog.getByRole('button', { name: 'Снять' }).click();
	await dialog.getByRole('button', { name: 'Готово' }).click();
	await expect(dialog).toBeHidden();
	await expect(tilesOf(panel)).toHaveCount(1);
});

test('an upload goes on after moving to the next order and tells which order it was', async ({
	page,
	request
}) => {
	const m = uniq('Ф');
	const first = await createOrder(request, { model: m });
	const second = await createOrder(request, { model: m });
	// The list is newest first: the second order is above the first.
	await openPanel(page, m, second.id);
	let release: () => void = () => {};
	const gate = new Promise<void>((r) => (release = r));
	await page.route(`**/api/v1/orders/${second.id}/attachments?*`, async (route) => {
		if (route.request().method() !== 'POST') return route.fallback();
		await gate;
		await route.fallback();
	});
	await dropOf(panelOf(page, second.id))
		.locator('input[type=file]')
		.setInputFiles(png('slow.png', 9));
	await expect(panelOf(page, second.id).getByText('Загружаю…').first()).toBeVisible();
	await page.keyboard.press('Alt+ArrowDown');
	await expect(panelOf(page, first.id)).toBeVisible();
	release();
	await expect(toastsOf(page).getByText(`Добавлено к заказу № ${second.id}: 1 фото`)).toBeVisible();
	await expect(tilesOf(panelOf(page, first.id))).toHaveCount(0);
	const list = (await (
		await request.get(`/api/v1/orders/${second.id}/attachments`)
	).json()) as Attachment[];
	expect(list).toHaveLength(1);
});

/** An order with two photos, its card open: the tiles are the photos. */
async function cardWithTwoPhotos(page: Page, request: Parameters<typeof createOrder>[0]) {
	const o = await createOrder(request, { model: uniq('У') });
	await uploadPhoto(request, o.id, tinyPng(21), 'one.png');
	await uploadPhoto(request, o.id, tinyPng(22), 'two.png');
	await openCard(page, o.id);
	await expect(tilesOf(cardOf(page))).toHaveCount(2);
	return o;
}
const onServer = async (request: Parameters<typeof createOrder>[0], id: number): Promise<number> =>
	((await (await request.get(`/api/v1/orders/${id}/attachments`)).json()) as Attachment[]).length;

async function deleteFirstPhoto(page: Page) {
	await tilesOf(cardOf(page)).first().click();
	const viewer = page.getByRole('dialog', { name: 'Просмотр фото' });
	await viewer.getByRole('button', { name: 'Удалить', exact: true }).click();
	await page.keyboard.press('Escape');
	await expect(viewer).toBeHidden();
}

test('a deleted photo waits 6 s for «Отменить»; then the request goes', async ({
	page,
	request
}) => {
	await page.clock.install();
	const o = await cardWithTwoPhotos(page, request);
	await deleteFirstPhoto(page);
	await expect(tilesOf(cardOf(page))).toHaveCount(1);
	await expect(toastsOf(page).getByText('Фото удалено')).toBeVisible();
	await expect(toastsOf(page).getByRole('button', { name: 'Отменить' })).toBeVisible();
	// Still on the server while the toast is on screen.
	expect(await onServer(request, o.id)).toBe(2);
	await page.clock.fastForward(6500);
	await expect.poll(() => onServer(request, o.id)).toBe(1);
	await expect(tilesOf(cardOf(page))).toHaveCount(1);
});

test('«Отменить» brings the photo back and no DELETE is sent', async ({ page, request }) => {
	await page.clock.install();
	const deletes: string[] = [];
	page.on('request', (r) => {
		if (r.method() === 'DELETE' && r.url().includes('/attachments/')) deletes.push(r.url());
	});
	const o = await cardWithTwoPhotos(page, request);
	await deleteFirstPhoto(page);
	await expect(tilesOf(cardOf(page))).toHaveCount(1);
	await toastsOf(page).getByRole('button', { name: 'Отменить' }).click();
	await expect(tilesOf(cardOf(page))).toHaveCount(2);
	await page.clock.fastForward(10_000);
	await page.waitForTimeout(300);
	expect(deletes).toEqual([]);
	expect(await onServer(request, o.id)).toBe(2);
});

test('leaving the page sends the waiting deletion at once (keepalive)', async ({
	page,
	request
}) => {
	const o = await cardWithTwoPhotos(page, request);
	await deleteFirstPhoto(page);
	await expect(tilesOf(cardOf(page))).toHaveCount(1);
	expect(await onServer(request, o.id)).toBe(2);
	// A real page unload: `pagehide` sends the request before the 6 s are over.
	await page.goto('/orders');
	await expect.poll(() => onServer(request, o.id)).toBe(1);
});

test('repair fields precede device details and a large album can be folded', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('Альбом') });
	for (let i = 0; i < 6; i++) await uploadPhoto(request, o.id, tinyPng(i + 1), `f${i}.png`);
	await openCard(page, o.id);
	const card = cardOf(page);
	const work = card.getByRole('heading', { name: 'Ремонт', exact: true });
	const device = card.getByRole('heading', { name: 'Устройство', exact: true });
	const workBox = await work.boundingBox();
	const deviceBox = await device.boundingBox();
	expect(workBox!.y).toBeLessThan(deviceBox!.y);
	await expect(tilesOf(card)).toHaveCount(4);
	await card.getByRole('button', { name: 'Показать все фото (6)' }).click();
	await expect(tilesOf(card)).toHaveCount(6);
	await card.getByRole('button', { name: 'Свернуть фото' }).click();
	await expect(tilesOf(card)).toHaveCount(4);
});

test('папка заказа открывается при редактировании в панели и полной карточке', async ({
	page,
	request
}) => {
	const marker = uniq('Папка');
	const order = await createOrder(request, { model: marker });
	await openPanel(page, marker, order.id);
	const panel = panelOf(page, order.id);
	await panel.getByRole('textbox', { name: 'Неисправность' }).fill(marker);
	await panel.getByRole('button', { name: 'Открыть папку заказа' }).click();
	const files = page.getByRole('dialog', { name: `Файлы заказа № ${order.id}` });
	const picker = page.waitForEvent('filechooser');
	await files.getByRole('button', { name: 'Добавить файл' }).click();
	await (await picker).setFiles(png('схема.png', 7));
	await expect(files.getByText('схема.png')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(files).toBeHidden();
	await expect(panel.getByRole('textbox', { name: 'Неисправность' })).toHaveValue(marker);
	await expect(tilesOf(panel)).toHaveCount(0);
	await panel.getByRole('button', { name: 'Развернуть заказ' }).click();
	const card = panel;
	await expect(card.getByRole('textbox', { name: 'Неисправность' })).toHaveValue(marker);
	await expect(card.getByRole('region', { name: 'Файлы' }).getByText('схема.png')).toBeVisible();
	await card.getByRole('button', { name: 'Открыть папку заказа' }).click();
	await files.getByRole('button', { name: 'Удалить файл: схема.png' }).click();
	await page.getByRole('alertdialog').getByRole('button', { name: 'Удалить', exact: true }).click();
	await expect(files.getByText('Файлов нет')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(card.getByRole('region', { name: 'Файлы' }).getByText('Файлов нет')).toBeVisible();
	await card.getByRole('button', { name: 'Открыть папку клиента' }).click();
	await expect(
		page
			.getByRole('dialog', { name: `Папка клиента № ${order.client_id}` })
			.getByRole('button', { name: `Заказ № ${order.id}` })
	).toBeVisible();
});

test('папка заказа показывает картинки, а браузер скачивает PDF и BRD без потери оригинала', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Просмотр') });
	const base = `/api/v1/orders/${order.id}`;
	const pdf = Buffer.from('%PDF-1.7');
	const board = Buffer.from('board');
	for (const [name, data] of [
		['плата.png', tinyPng(5)],
		['схема.PDF', pdf],
		['плата.brd', board]
	] as const) {
		const result = await request.post(`${base}/files`, {
			params: { name },
			headers: { 'Content-Type': 'application/octet-stream' },
			data
		});
		expect(result.ok()).toBe(true);
	}

	await openCard(page, order.id);
	await page.getByRole('button', { name: 'Открыть папку заказа' }).click();
	const folder = page.getByRole('dialog', { name: `Файлы заказа № ${order.id}` });
	const button = (name: string) => folder.getByRole('button', { name, exact: true });
	const downloads: string[] = [];
	page.on('download', (file) => downloads.push(file.suggestedFilename()));
	await button('плата.png').click();
	const image = page.getByRole('dialog', { name: 'плата.png' });
	await expect(image.getByRole('img', { name: 'плата.png' })).toHaveJSProperty('naturalWidth', 2);
	const picture = image.getByRole('img', { name: 'плата.png' });
	const width = await picture.evaluate((el) => el.clientWidth);
	await image.getByRole('button', { name: 'Увеличить' }).click();
	await expect.poll(() => picture.evaluate((el) => el.clientWidth)).toBeGreaterThan(width);
	await page.keyboard.press('Escape');
	await expect(image).toBeHidden();
	expect(downloads).toEqual([]);

	const { readFile } = await import('node:fs/promises');
	for (const [label, expected] of [
		['Скачать: плата.png', tinyPng(5)],
		['схема.PDF', pdf],
		['плата.brd', board]
	] as const) {
		const saving = page.waitForEvent('download');
		await button(label).click();
		const file = await saving;
		expect((await readFile(await file.path())).equals(expected)).toBe(true);
	}
	expect(downloads).toEqual(['плата.png', 'схема.PDF', 'плата.brd']);
});

test('папка заказа сохраняет вложенный файл больше 25 МБ и выделяет исходный заказ', async ({
	page,
	request
}) => {
	const source = await createOrder(request, { model: uniq('Плата') });
	const sibling = await createOrder(request, { client: { existing: source.client_id } });
	await openCard(page, source.id);
	await page.getByRole('button', { name: 'Открыть папку заказа' }).click();
	const tree = page.getByRole('navigation', { name: 'Папки заказов' });
	const current = tree.getByRole('button', { name: `Заказ № ${source.id}`, exact: true });
	await expect(current).toContainText('Текущий');
	const content = page
		.getByRole('dialog', { name: `Файлы заказа № ${source.id}` })
		.getByRole('region', { name: 'Содержимое папки' });
	await content.getByRole('button', { name: 'Новая папка' }).click();
	const prompt = page.getByRole('dialog', { name: 'Новая папка' });
	await prompt.getByRole('textbox', { name: 'Имя папки' }).fill('Прошивки');
	await prompt.getByRole('button', { name: /^Создать/ }).click();
	await tree.getByRole('button', { name: 'Прошивки' }).click();
	await expect(tree.getByRole('button', { name: 'Прошивки' })).toHaveAttribute(
		'aria-current',
		'page'
	);
	const picker = page.waitForEvent('filechooser');
	await content.getByRole('button', { name: 'Добавить файлы' }).click();
	const bytes = Buffer.alloc(26 * 1024 * 1024, 17);
	await (
		await picker
	).setFiles({ name: 'BIOS.bin', mimeType: 'application/octet-stream', buffer: bytes });
	await expect(content.getByRole('listitem').filter({ hasText: 'BIOS.bin' })).toContainText(
		'26 МБ'
	);
	await tree.getByRole('button', { name: `Заказ № ${sibling.id}`, exact: true }).click();
	await expect(current).toContainText('Текущий');
	await expect(
		page.getByRole('dialog', { name: `Файлы заказа № ${sibling.id}` }).getByText('Файлов нет')
	).toBeVisible();
	await current.click();
	await tree.getByRole('button', { name: 'Прошивки' }).click();
	const download = page.waitForEvent('download');
	await content.getByRole('button', { name: 'Скачать: BIOS.bin' }).click();
	const saved = await download;
	expect(saved.suggestedFilename()).toBe('BIOS.bin');
	const { readFile } = await import('node:fs/promises');
	expect((await readFile(await saved.path())).equals(bytes)).toBe(true);
});
