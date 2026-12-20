import { expect, test, type Page } from '@playwright/test';
import { createOrder, statusId, uniq } from './support/api';

// The orders screen on the server of 4173 (open mode). The database is shared by every test and both
// browsers: each test marks its orders with a unique model and narrows the list with «/» to it.

async function mod(page: Page): Promise<'Meta' | 'Control'> {
	const mac = await page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));
	return mac ? 'Meta' : 'Control';
}

const gridOf = (page: Page) => page.getByRole('grid', { name: 'Заказы' });
const rowsOf = (page: Page, marker: string) =>
	gridOf(page).getByRole('row').filter({ hasText: marker });
/** The row whose «№» cell is this number: a plain text match would also find it in times and phones. */
const numberCell = (page: Page, id: number) =>
	page.getByRole('gridcell', { name: String(id), exact: true });
const filterOf = (page: Page) => page.getByRole('searchbox', { name: 'Фильтр списка' });
const chipsOf = (page: Page) => page.getByRole('group', { name: 'Быстрые фильтры' });
const chip = (page: Page, name: string) =>
	chipsOf(page).getByRole('button', { name: new RegExp(`^${name}`) });
const navOf = (page: Page) => page.getByRole('navigation', { name: 'Разделы' });
const panelOf = (page: Page, id: number) =>
	page.getByRole('dialog', { name: new RegExp(`^№ ${id}(?!\\d)`) });

async function openOrders(page: Page, search = '') {
	await page.goto(`/orders${search}`);
	await expect(gridOf(page)).toBeVisible();
}

/** Narrows the list to the orders of this test. */
async function narrow(page: Page, marker: string) {
	await filterOf(page).fill(marker);
	await expect(page).toHaveURL(new RegExp(`q=${encodeURIComponent(marker)}`));
}

test('quick filters and counts follow the server', async ({ page, request }) => {
	const m = uniq('M');
	const diag = await statusId(request, 'Диагностика');
	const ready = await statusId(request, 'Готов');
	await createOrder(request, { model: m, status_id: diag });
	await createOrder(request, { model: m, status_id: diag });
	await createOrder(request, { model: m, status_id: ready });

	await openOrders(page);
	await expect(chip(page, 'В работе')).toHaveAttribute('aria-pressed', 'true');
	await narrow(page, m);
	await expect(rowsOf(page, m)).toHaveCount(2);

	await chip(page, 'Готов').click();
	await expect(rowsOf(page, m)).toHaveCount(1);
	await expect(chip(page, 'Готов')).toHaveAttribute('aria-pressed', 'true');
	await expect(chip(page, 'В работе')).toHaveAttribute('aria-pressed', 'false');

	await chip(page, 'Диагностика').click({ modifiers: [await mod(page)] });
	await expect(rowsOf(page, m)).toHaveCount(3);
	await expect(page).toHaveURL(new RegExp(`chips=${ready}%2C${diag}|chips=${ready},${diag}`));

	const count = Number(await chip(page, 'Готов').locator('.count').textContent());
	expect(count).toBeGreaterThanOrEqual(1);
	// «Выданные» is a sum over the issued statuses and has a number like «В работе».
	await expect(chip(page, 'Выданные').locator('.count')).toHaveText(/^\d+$/);
});

test('filters menu narrows by brand ignoring case', async ({ page, request }) => {
	const m = uniq('M');
	const diag = await statusId(request, 'Диагностика');
	await createOrder(request, { model: m, brand: 'samsung', status_id: diag });
	await createOrder(request, { model: m, brand: 'Samsung', status_id: diag });
	await createOrder(request, { model: m, brand: 'Apple', status_id: diag });

	await openOrders(page);
	await narrow(page, m);
	await expect(rowsOf(page, m)).toHaveCount(3);

	await page.getByRole('button', { name: /^Фильтры/ }).click();
	const menu = page.getByRole('dialog', { name: 'Фильтры' });
	await menu.getByRole('combobox', { name: 'Бренд' }).fill('SAMSUNG');
	await menu.getByRole('button', { name: 'Применить' }).click();
	await expect(menu).toBeHidden();
	await expect(rowsOf(page, m)).toHaveCount(2);
	await expect(page.getByText('Бренд: SAMSUNG', { exact: true })).toBeVisible();

	await page.getByRole('button', { name: 'Убрать «Бренд: SAMSUNG»' }).click();
	await expect(rowsOf(page, m)).toHaveCount(3);
	await expect(page.getByText('Бренд: SAMSUNG', { exact: true })).toHaveCount(0);
});

test('sorting by device and hiding a column survive a reload', async ({ page, request }) => {
	const m = uniq('M');
	const diag = await statusId(request, 'Диагностика');
	for (const brand of ['Bbb', 'aaa', 'Ccc']) {
		await createOrder(request, { model: m, brand, status_id: diag });
	}
	await openOrders(page);
	await narrow(page, m);
	const header = gridOf(page).getByRole('columnheader', { name: 'Устройство' });
	await header.getByRole('button').click();
	await expect(header).toHaveAttribute('aria-sort', 'descending');
	await expect(rowsOf(page, m).first()).toContainText('Ccc');
	await header.getByRole('button').click();
	await expect(header).toHaveAttribute('aria-sort', 'ascending');
	await expect(rowsOf(page, m).first()).toContainText('aaa');
	await expect(rowsOf(page, m).last()).toContainText('Ccc');
	await expect(page).toHaveURL(/sort=device&desc=0/);

	await gridOf(page).getByRole('button', { name: 'Колонки' }).click();
	await page.getByRole('checkbox', { name: 'Мастер', exact: true }).uncheck();
	await page.keyboard.press('Escape');
	await expect(gridOf(page).getByRole('columnheader', { name: 'Мастер' })).toHaveCount(0);

	await page.reload();
	await expect(rowsOf(page, m)).toHaveCount(3);
	await expect(rowsOf(page, m).first()).toContainText('aaa');
	await expect(gridOf(page).getByRole('columnheader', { name: 'Устройство' })).toHaveAttribute(
		'aria-sort',
		'ascending'
	);
	await expect(gridOf(page).getByRole('columnheader', { name: 'Мастер' })).toHaveCount(0);
	await expect(filterOf(page)).toHaveValue(m);
});

test('«Позвонить» in «Требуют внимания» shows orders that need a call', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const call = await createOrder(request, { model: m, need_call: true });
	await createOrder(request, { model: m, need_call: false });
	await openOrders(page);
	await navOf(page)
		.getByRole('link', { name: /Позвонить/ })
		.click();
	await expect(page).toHaveURL(/attention=call/);
	await narrow(page, m);
	await expect(rowsOf(page, m)).toHaveCount(1);
	await expect(rowsOf(page, m)).toContainText(String(call.id));
	// The quick filters do not decide here.
	await expect(chipsOf(page).getByRole('button', { pressed: true })).toHaveCount(0);

	// A chip leaves «Требуют внимания».
	await chip(page, 'Все').click();
	await expect(page).not.toHaveURL(/attention=/);
	await expect(rowsOf(page, m)).toHaveCount(2);
});

test('back button restores the previous view', async ({ page, request }) => {
	const m = uniq('M');
	await createOrder(request, { model: m, status_id: await statusId(request, 'Готов') });
	await openOrders(page);
	await chip(page, 'Готов').click();
	await expect(chip(page, 'Готов')).toHaveAttribute('aria-pressed', 'true');
	await chip(page, 'Все').click();
	await expect(chip(page, 'Все')).toHaveAttribute('aria-pressed', 'true');
	await page.goBack();
	await expect(chip(page, 'Готов')).toHaveAttribute('aria-pressed', 'true');
	await expect(chip(page, 'Все')).toHaveAttribute('aria-pressed', 'false');
	await page.goBack();
	await expect(chip(page, 'В работе')).toHaveAttribute('aria-pressed', 'true');
});

test('the list filter: «/» focuses it, typing narrows, back brings it back', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openOrders(page);
	await gridOf(page).focus();
	await page.keyboard.press('/');
	await expect(filterOf(page)).toBeFocused();
	await page.keyboard.type(m);
	// Once typing pauses the text goes to the address in place of the current entry.
	await expect(page).toHaveURL(new RegExp(`/orders\\?q=${m}$`));
	await expect(rowsOf(page, m)).toHaveCount(1);
	await expect(rowsOf(page, m)).toContainText(String(o.id));
	await chip(page, 'Все').click();
	await expect(chip(page, 'Все')).toHaveAttribute('aria-pressed', 'true');
	await page.goBack();
	await expect(filterOf(page)).toHaveValue(m);
	await expect(chip(page, 'В работе')).toHaveAttribute('aria-pressed', 'true');
});

test('typing n in the list filter does not open intake', async ({ page }) => {
	await openOrders(page);
	const filter = filterOf(page);
	await filter.focus();
	await page.keyboard.press('n');
	await expect(filter).toHaveValue('n');
	await expect(page.getByRole('dialog', { name: 'Новый заказ' })).toHaveCount(0);
});

test('the list filter ignores case and ё: «елкин» finds «ЁЛКИН»', async ({ page, request }) => {
	const name = uniq('ЁЛКИН').toUpperCase();
	const o = await createOrder(request, { clientName: name });
	await openOrders(page);
	await gridOf(page).focus();
	await page.keyboard.press('/');
	await page.keyboard.type(name.toLowerCase().replaceAll('ё', 'е'));
	await expect(rowsOf(page, name)).toHaveCount(1);
	await expect(rowsOf(page, name)).toContainText(String(o.id));
});

test('a row opens its order in the panel and stays marked', async ({ page, request }) => {
	const m = uniq('M');
	const first = await createOrder(request, { model: m });
	const second = await createOrder(request, { model: m });
	await openOrders(page);
	await narrow(page, m);
	const row = rowsOf(page, m).filter({ has: numberCell(page, first.id) });
	await row.getByRole('gridcell').nth(3).click();
	await expect(panelOf(page, first.id)).toBeVisible();
	await expect(row).toHaveAttribute('aria-current', 'true');
	// The panel goes along the list: newest first, so the older order is next after the newer one.
	expect(second.id).toBeGreaterThan(first.id);
	await page.getByRole('button', { name: 'Предыдущая запись' }).click();
	await expect(panelOf(page, second.id)).toBeVisible();
	await expect(rowsOf(page, m).filter({ has: numberCell(page, second.id) })).toHaveAttribute(
		'aria-current',
		'true'
	);
});

test('a client in the address shows all their orders under a chip', async ({ page, request }) => {
	const marker = uniq('a').split('-')[1]!;
	const mine = await createOrder(request, {
		clientName: `ТЕСТОВА ${marker.toUpperCase()}`,
		model: uniq('M'),
		status_id: await statusId(request, 'Готов')
	});
	await createOrder(request, { model: uniq('M') });
	// «все» of a client's orders on «Клиенты» leads here.
	await openOrders(page, `?client=${mine.client_id}&chips=all`);
	await expect(page.getByText(/^Клиент: Тестова/)).toBeVisible();
	// Every order of the client, not only those in work.
	await expect(chip(page, 'Все')).toHaveAttribute('aria-pressed', 'true');
	await expect(
		gridOf(page)
			.getByRole('row')
			.filter({ has: numberCell(page, mine.id) })
	).toHaveCount(1);
	// The header and the one order of the client.
	await expect(gridOf(page).getByRole('row')).toHaveCount(2);
	await page.getByRole('button', { name: /^Убрать «Клиент: / }).click();
	await expect(page).not.toHaveURL(/client=/);
});

test('nothing found offers to reset the filters', async ({ page }) => {
	await openOrders(page);
	await narrow(page, uniq('нет-такого'));
	await expect(page.getByText('Ничего не нашлось')).toBeVisible();
	await page.getByRole('button', { name: 'Сбросить фильтры' }).click();
	await expect(filterOf(page)).toHaveValue('');
	await expect(page).toHaveURL(/\/orders$/);
	await expect(chip(page, 'В работе')).toHaveAttribute('aria-pressed', 'true');
});

test('a saved view appears in «Мои виды», opens and can be removed', async ({ page, request }) => {
	const m = uniq('M');
	await createOrder(request, { model: m, status_id: await statusId(request, 'Готов') });
	await openOrders(page);
	await chip(page, 'Готов').click();
	await narrow(page, m);
	await page.getByRole('button', { name: /^Фильтры/ }).click();
	await page.getByRole('button', { name: 'Сохранить вид…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Сохранить вид' });
	await dialog.getByRole('textbox', { name: 'Название' }).fill('Готовые для проверки');
	await dialog.getByRole('button', { name: 'Сохранить' }).click();
	await expect(dialog).toBeHidden();

	const link = navOf(page).getByRole('link', { name: 'Готовые для проверки' });
	await expect(link).toBeVisible();
	await expect(link).toHaveAttribute('aria-current', 'page');
	await chip(page, 'Все').click();
	await expect(link).not.toHaveAttribute('aria-current', 'page');
	await link.click();
	await expect(chip(page, 'Готов')).toHaveAttribute('aria-pressed', 'true');
	await expect(filterOf(page)).toHaveValue(m);
	await expect(rowsOf(page, m)).toHaveCount(1);

	await page.reload();
	await navOf(page).getByRole('button', { name: 'Удалить вид' }).click();
	await expect(link).toHaveCount(0);
	expect(await page.evaluate(() => localStorage.getItem('mw.views'))).toBe('[]');
});

test('saving a view applies the filters being edited', async ({ page, request }) => {
	const m = uniq('M');
	const brand = uniq('B');
	const diag = await statusId(request, 'Диагностика');
	await createOrder(request, { model: m, brand, status_id: diag });
	await createOrder(request, { model: m, brand: 'Apple', status_id: diag });
	await openOrders(page);
	await narrow(page, m);
	await expect(rowsOf(page, m)).toHaveCount(2);

	// A brand is chosen, «Применить» is not pressed: saving the view applies it.
	await page.getByRole('button', { name: /^Фильтры/ }).click();
	const menu = page.getByRole('dialog', { name: 'Фильтры' });
	await menu.getByRole('combobox', { name: 'Бренд' }).fill(brand);
	await menu.getByRole('button', { name: 'Сохранить вид…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Сохранить вид' });
	await dialog.getByRole('textbox', { name: 'Название' }).fill('Один бренд');
	await dialog.getByRole('button', { name: 'Сохранить' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByText(`Бренд: ${brand}`, { exact: true })).toBeVisible();
	await expect(rowsOf(page, m)).toHaveCount(1);

	// The saved view brings the brand back from another view.
	await navOf(page)
		.getByRole('link', { name: /^Заказы/ })
		.click();
	await expect(page).toHaveURL(/\/orders$/);
	await expect(page.getByText(`Бренд: ${brand}`, { exact: true })).toHaveCount(0);
	await navOf(page).getByRole('link', { name: 'Один бренд' }).click();
	await expect(page).toHaveURL(new RegExp(`brand=${brand}`));
	await expect(page.getByText(`Бренд: ${brand}`, { exact: true })).toBeVisible();
	await expect(rowsOf(page, m)).toHaveCount(1);
	await expect(rowsOf(page, m)).toContainText(brand);
});

test.describe('on a phone', () => {
	test.use({ viewport: { width: 390, height: 844 } });

	test('phone layout shows cards', async ({ page, request }) => {
		const m = uniq('M');
		const o = await createOrder(request, { model: m });
		await page.goto('/orders');
		await expect(gridOf(page)).toHaveCount(0);
		await narrow(page, m);
		const card = page.getByRole('button', { name: new RegExp(`№ ${o.id}(?!\\d)`) });
		await expect(card).toBeVisible();
		await expect(card).toContainText(m);
		await card.click();
		await expect(panelOf(page, o.id)).toBeVisible();
	});
});

test('a list that finds nothing keeps its message in sight when the columns are wider', async ({
	page
}) => {
	// 900 wide: the columns at their minimum are wider than the table, it scrolls sideways.
	await page.setViewportSize({ width: 900, height: 720 });
	await openOrders(page, `?q=${uniq('Пусто')}`);
	const grid = gridOf(page);
	const message = grid.getByText('Ничего не нашлось');
	await expect(message).toBeVisible();
	expect(await grid.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
	const seen = await grid.evaluate((el) => {
		const r = el.getBoundingClientRect();
		return { left: r.left + el.clientLeft, width: el.clientWidth };
	});
	const box = await message.boundingBox();
	expect(Math.abs(box!.x + box!.width / 2 - (seen.left + seen.width / 2))).toBeLessThan(2);
});

// Decision 51: the text columns share the spare width. 1280×720 with the full menu: every default column
// fits without scrolling sideways; 4K: the columns reach the right edge of the table.
for (const [name, width, height] of [
	['1280×720', 1280, 720],
	['4K', 3840, 2160]
] as const) {
	test.describe(`the table at ${name}`, () => {
		test.use({ screen: { width, height }, viewport: { width, height: height - 70 } });

		test('fills its width without scrolling sideways', async ({ page, request }) => {
			const m = uniq('M');
			await createOrder(request, { model: m });
			await openOrders(page);
			await narrow(page, m);
			const grid = gridOf(page);
			await expect(rowsOf(page, m)).toHaveCount(1);
			const fit = await grid.evaluate((el) => {
				const right = el.getBoundingClientRect().left + el.clientLeft + el.clientWidth;
				const heads = [...el.querySelectorAll('[role="columnheader"]')];
				return {
					sideways: el.scrollWidth - el.clientWidth,
					gap: Math.round(right - heads.at(-1)!.getBoundingClientRect().right),
					columns: heads.length
				};
			});
			// The check box, nine columns, «Колонки».
			expect(fit).toEqual({ sideways: 0, gap: 0, columns: 11 });
			// Text takes what is left: «Клиент» is wider than its 200px (×1.5 at 4K) only when there is room.
			const client = await grid.getByRole('columnheader', { name: 'Клиент' }).boundingBox();
			if (width > 3000) expect(client!.width).toBeGreaterThan(300);
		});
	});
}

test('сортировка возвращает список к началу', async ({ page, request }) => {
	const marker = uniq('Прокрутка');
	for (let i = 0; i < 30; i++) await createOrder(request, { model: marker, brand: 'Марка ' + i });
	await page.setViewportSize({ width: 1280, height: 550 });
	await openOrders(page, '?q=' + encodeURIComponent(marker));
	const grid = gridOf(page);
	await expect(rowsOf(page, marker).first()).toBeVisible();
	await grid.evaluate((el) => (el.scrollTop = 500));
	await expect.poll(() => grid.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
	const header = grid.getByRole('columnheader', { name: 'Устройство' });
	await header.getByRole('button').click();
	await expect(header).toHaveAttribute('aria-sort', 'descending');
	await expect.poll(() => grid.evaluate((el) => el.scrollTop)).toBe(0);
});
