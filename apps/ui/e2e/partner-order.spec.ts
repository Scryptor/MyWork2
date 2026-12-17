import { expect, test as base, type Page } from '@playwright/test';
import type { Order } from '$api/Order';
import { createOrder, deleteOrder, fetchOrder, uniq } from './support/api';
import { ownOrigin } from './support/fresh';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('partnerOrder', browserName))
});

// Если проверка прервётся со скрытым полем, следующий сценарий всё равно сможет его изменить.
test.afterEach(async ({ request }) => {
	const response = await request.patch('/api/v1/settings', {
		data: { show_partner_order_number: true }
	});
	expect(response.ok()).toBe(true);
});

const partner = { name: 'Номер заказа партнёра' };
const editPartner = { name: 'Изменить номер заказа партнёра' };
const setting = { name: /Показывать поле «Номер заказа партнёра»/ };
const sheet = (page: Page) => page.getByRole('dialog', { name: 'Новый заказ' });
const filter = (page: Page) => page.getByRole('searchbox', { name: 'Фильтр списка' });

async function intake(page: Page) {
	await page.goto('/orders');
	await expect(filter(page)).toBeVisible();
	await page.keyboard.press('n');
	await expect(sheet(page)).toBeVisible();
	return sheet(page);
}

async function search(page: Page, query: string) {
	const mac = await page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));
	await page.keyboard.press(`${mac ? 'Meta' : 'Control'}+KeyF`);
	const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await palette.getByRole('combobox').fill(query);
	return palette.getByRole('option');
}

test('номер партнёра при приёмке, совпадение номеров и скрытие только поля ввода', async ({
	page,
	request
}) => {
	const current = await request.get('/api/v1/orders/next-number');
	const next = Math.max(1220, (await current.json()).next);
	expect((await request.put('/api/v1/orders/next-number', { data: { next } })).ok()).toBe(true);
	const own = await createOrder(request, { clientName: uniq('Анна'), model: 'iPad Air' });
	const number = String(own.id);
	const mark = `У партнёра № ${number}`;
	const beacon = await createOrder(request, {
		clientName: uniq('СЦ Маяк'),
		model: 'iPhone 13',
		partner_order_number: number
	});
	const form = await intake(page);
	await expect(form.getByRole('textbox', partner)).toHaveCount(0);
	await form.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('СЦ Орбита'));
	await form.getByRole('button', partner).click();
	const input = form.getByRole('textbox', partner);
	await expect(input).toBeFocused();
	await expect(input).toHaveAccessibleDescription(/Если это обычный заказ, оставьте поле пустым/);
	await input.fill(number);
	await form.getByRole('combobox', { name: /^Тип устройства/ }).fill('Смартфон');
	await form.getByRole('combobox', { name: /^Бренд/ }).fill('Samsung');
	await form.getByRole('combobox', { name: /^Модель/ }).fill('Galaxy A52');
	await form.getByRole('textbox', { name: /^Неисправность/ }).fill(uniq('Нет звука'));
	const accepted = page.waitForResponse(
		(r) => r.request().method() === 'POST' && r.url().endsWith('/api/v1/orders')
	);
	await form.getByRole('button', { name: 'Ещё устройство' }).click();
	const orbit: Order = await (await accepted).json();
	expect(orbit.partner_order_number).toBe(number);
	await expect(form.getByText(/СЦ Орбита/).first()).toBeVisible();
	await form.getByRole('button', partner).click();
	await expect(input).toHaveValue('');
	await form.getByRole('button', { name: 'Закрыть' }).click();

	for (let i = 0; i < 6; i++) {
		await createOrder(request, { serial: uniq(`IMEI-${number}`) });
	}
	const options = await search(page, number);
	await expect(options.first()).toContainText('Наш номер');
	await expect(options.first()).toContainText(`№ ${own.id}`);
	await expect(options.nth(1)).toContainText(`№ ${orbit.id}`);
	await expect(options.nth(1)).toContainText(mark);
	await expect(options.nth(1)).toContainText('СЦ Орбита');
	await expect(options.nth(1)).toContainText('Samsung Galaxy A52');
	await expect(options.nth(1)).toContainText('Диагностика');
	await expect(options.nth(2)).toContainText(mark);
	await expect(options.nth(2)).toContainText(`№ ${beacon.id}`);
	await expect(options.nth(2)).toContainText('СЦ Маяк');
	await page.keyboard.press('ArrowDown');
	await expect(options.nth(1)).toHaveAttribute('aria-selected', 'true');
	await page.keyboard.press('Enter');
	const panel = page.getByRole('dialog', { name: new RegExp(`^№ ${orbit.id}\\b`) });
	await expect(panel.getByText(`Заказ партнёра № ${number}`)).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
	await filter(page).fill(number);
	const rows = page.getByRole('row').filter({ has: page.getByRole('gridcell') });
	await expect(rows.first()).toContainText('Наш номер');
	await expect(rows.nth(1)).toContainText(mark);
	await expect(rows.nth(1)).toContainText('Орбита');
	await expect(rows.nth(2)).toContainText('Маяк');
	const grid = page.getByRole('grid', { name: 'Заказы' });
	await expect.poll(() => grid.evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
	const label = rows.nth(1).getByText(mark, { exact: true });
	expect(await label.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	await filter(page).fill(`Орбита ${number}`);
	await expect(rows).toHaveCount(1);
	await expect(rows.first()).toContainText(mark);

	await page.goto('/settings/orders');
	const toggle = page.getByRole('switch', setting);
	await expect(toggle).toBeChecked();
	await toggle.click();
	await expect(toggle).not.toBeChecked();
	await expect
		.poll(
			async () => (await (await request.get('/api/v1/settings')).json()).show_partner_order_number
		)
		.toBe(false);
	await intake(page);
	await expect(form.getByRole('button', partner)).toHaveCount(0);
	await expect(input).toHaveCount(0);
	await form.getByRole('button', { name: 'Закрыть' }).click();
	await page.goto(`/orders/${orbit.id}`);
	await expect(page.getByText(`Заказ партнёра № ${number}`)).toBeVisible();
	await expect(page.getByRole('button', editPartner)).toHaveCount(0);
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/orders');
	await filter(page).fill(`Орбита ${number}`);
	const card = page.getByRole('button').filter({ hasText: mark });
	await expect(card).toHaveCount(1);
	await expect(card).toContainText('Орбита');
	await expect(card).toContainText('Samsung Galaxy A52');
	const phoneOptions = await search(page, number);
	await expect(phoneOptions.nth(1)).toContainText(mark);
	await expect(phoneOptions.nth(1)).toContainText('СЦ Орбита');
	await expect
		.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
		.toBe(true);
	await page.keyboard.press('Escape');

	await page.goto('/settings/orders');
	await expect(toggle).not.toBeChecked();
	await toggle.click();
	await expect
		.poll(
			async () => (await (await request.get('/api/v1/settings')).json()).show_partner_order_number
		)
		.toBe(true);
	await page.goto(`/orders/${orbit.id}`);
	await page.getByRole('button', editPartner).click();
	const edit = page.getByRole('textbox', partner);
	await edit.fill('СЦ-007/26');
	await edit.press('Enter');
	await expect
		.poll(async () => (await fetchOrder(request, orbit.id)).partner_order_number)
		.toBe('СЦ-007/26');
	await page.goto('/orders');
	await filter(page).fill('сц00726');
	await expect(
		page.getByRole('button').filter({ hasText: 'У партнёра № СЦ-007/26' })
	).toContainText('Орбита');
});

test('удалённый заказ не мешает выбору по Enter, правка в панели видна сразу в строке', async ({
	page,
	request
}) => {
	const own = await createOrder(request, { model: uniq('Планшет') });
	const number = String(own.id);
	const service = await createOrder(request, {
		clientName: uniq('СЦ Атлас'),
		partner_order_number: number
	});
	await deleteOrder(request, own.id);
	await page.goto('/orders');
	await filter(page).fill('Атлас');
	const row = page.getByRole('row').filter({ hasText: 'Атлас' });
	await expect(row).toContainText(`У партнёра № ${number}`);
	const options = await search(page, number);
	await expect(options.first()).toContainText(`№ ${service.id}`);
	await expect(options.first()).toHaveAttribute('aria-selected', 'true');
	await page.keyboard.press('Enter');
	const panel = page.getByRole('dialog', { name: new RegExp(`^№ ${service.id}\\b`) });
	await panel.getByRole('button', editPartner).click();
	const field = panel.getByRole('textbox', partner);
	await field.fill('А-0052');
	await field.press('Enter');
	await expect(panel.getByText('Заказ партнёра № А-0052')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
	await expect(row).toContainText('У партнёра № А-0052');
	await expect(row).not.toContainText(`У партнёра № ${number}`);
});
