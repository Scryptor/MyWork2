import type { DocumentPages } from '$api/DocumentPages';
import fs from 'node:fs/promises';
import { expect, test } from '@playwright/test';
import { createOrder, sessionToken, uniq } from './support/api';
import { signInAdmin, submitLogin } from './support/ui';
import { pdfPageCount } from './support/pdf';

// «Печать ▾» of the selection bar (server of 4173, open mode). A browser prints nothing itself: the menu
// has only «Сохранить PDF», which gives one file with a sticker of each selected order. The core tests pin
// the number of pages; here the file is the server's, named by its count.

test('«Сохранить PDF» of three selected orders is one file named after their number', async ({
	page,
	request
}) => {
	const marker = uniq('BP');
	const ids = [
		(await createOrder(request, { model: marker })).id,
		(await createOrder(request, { model: marker })).id,
		(await createOrder(request, { model: marker })).id
	];
	await page.goto(`/orders?q=${encodeURIComponent(marker)}&chips=all`);
	const grid = page.getByRole('grid', { name: 'Заказы' });
	for (const id of ids) {
		await expect(
			grid
				.getByRole('row')
				.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) })
		).toBeVisible();
	}
	await grid.getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
	const bar = page.getByRole('region', { name: 'Выбранные строки' });
	await expect(bar).toContainText('Выбрано 3');

	await bar.getByRole('button', { name: 'Печать' }).click();
	const menu = page.getByRole('menu', { name: 'Печать' });
	// No printer in a browser: only the PDF section.
	await expect(menu.getByRole('group', { name: 'Печать' })).toHaveCount(0);
	const save = menu.getByRole('group', { name: 'Сохранить PDF' });
	const download = page.waitForEvent('download');
	await save.getByRole('menuitem', { name: 'Наклейка' }).click();
	const file = await download;

	expect(file.suggestedFilename()).toBe('naklejka-3.pdf');
	const path = await file.path();
	const bytes = await fs.readFile(path);
	expect(bytes.subarray(0, 4).toString('latin1')).toBe('%PDF');
});

test.describe('смена сеанса при сохранении пачки', () => {
	test.use({ baseURL: 'http://127.0.0.1:4174' });

	for (const outcome of ['файл', 'отказ']) {
		test(`после выхода и нового входа прежний ответ игнорируется · ${outcome}`, async ({
			page,
			playwright,
			baseURL
		}) => {
			await signInAdmin(page);
			const marker = uniq('Пачка');
			const api = await playwright.request.newContext({
				baseURL,
				extraHTTPHeaders: { Authorization: 'Bearer ' + (await sessionToken(page)) }
			});
			try {
				await createOrder(api, { model: marker, malfunction: 'осмотр '.repeat(1000) });
				await createOrder(api, { model: marker });
			} finally {
				await api.dispose();
			}
			await page.goto(`/orders?q=${encodeURIComponent(marker)}&chips=all`);
			const grid = page.getByRole('grid', { name: 'Заказы' });
			await grid.getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
			const bar = page.getByRole('region', { name: 'Выбранные строки' });
			await expect(bar).toContainText('Выбрано 2');
			const path = '/api/v1/documents/intake_act/batch';
			const ready = Promise.withResolvers<void>();
			const release = Promise.withResolvers<void>();
			const oldError = 'Ошибка прежнего сеанса';
			await page.route('**' + path, async (route) => {
				const response = await route.fetch();
				await expect(response).toBeOK();
				expect(response.headers()['x-mw-split-acts']).toBe('1');
				ready.resolve();
				await release.promise;
				if (outcome === 'файл') await route.fulfill({ response });
				else await route.fulfill({ status: 404, json: { code: 'not_found', message: oldError } });
			});
			const downloads: string[] = [];
			page.on('download', (file) => downloads.push(file.suggestedFilename()));
			const done = page.waitForEvent('requestfinished', (request) => request.url().endsWith(path));
			try {
				await bar.getByRole('button', { name: 'Печать' }).click();
				await page.getByRole('menuitem', { name: 'Акт приёма', exact: true }).click();
				await ready.promise;
				await page.getByRole('button', { name: /Администратор/ }).click();
				await page.getByRole('menuitem', { name: 'Выйти' }).click();
				await expect(page).toHaveURL(/\/login$/);
				await submitLogin(page);
				await expect(page).toHaveURL(/\/orders$/);
			} finally {
				release.resolve();
			}
			await done;
			await page.evaluate(
				() =>
					new Promise<void>((complete) =>
						requestAnimationFrame(() => requestAnimationFrame(() => complete()))
					)
			);
			const notices = page.getByRole('status', { name: 'Уведомления' });
			await expect(notices).not.toContainText(oldError);
			await expect(notices).not.toContainText('Два экземпляра не поместились');
			expect(downloads).toEqual([]);
		});
	}
});

test('в общем PDF один длинный акт даёт одно предупреждение о переносе', async ({
	page,
	request
}) => {
	const marker = uniq('Пачка');
	const long = await createOrder(request, { model: marker, malfunction: 'осмотр '.repeat(1_000) });
	const short = await createOrder(request, { model: marker });
	const raster = await request.get(
		'/api/v1/orders/' + long.id + '/documents/intake_act?format=png'
	);
	await expect(raster).toBeOK();
	const pages = (await raster.json()) as DocumentPages;
	expect(pages.split_acts).toBe(1);
	expect(pages.pages.length).toBeGreaterThan(1);
	await page.goto('/orders?q=' + encodeURIComponent(marker) + '&chips=all');
	const grid = page.getByRole('grid', { name: 'Заказы' });
	for (const { id } of [long, short]) {
		await expect(grid.getByRole('gridcell', { name: String(id), exact: true })).toBeVisible();
	}
	await grid.getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
	const bar = page.getByRole('region', { name: 'Выбранные строки' });
	await expect(bar).toContainText('Выбрано 2');
	await bar.getByRole('button', { name: 'Печать' }).click();
	const pending = page.waitForResponse((response) =>
		response.url().endsWith('/api/v1/documents/intake_act/batch')
	);
	const download = page.waitForEvent('download');
	await page.getByRole('menuitem', { name: 'Акт приёма', exact: true }).click();
	expect((await pending).headers()['x-mw-split-acts']).toBe('1');
	const pdf = await fs.readFile(await (await download).path());
	expect(pdfPageCount(pdf)).toBe(pages.pages.length + 1);
	await expect(
		page.getByRole('status', { name: 'Уведомления' }).getByText(/Актов с переносом — 1/)
	).toHaveCount(1);
});
