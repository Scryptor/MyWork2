import { expect, type Page, type Locator } from '@playwright/test';
import { test as base } from './support/intake';
import type { Order } from '$api/Order';
import { createClient, fetchClient, uniq, uniqPhone } from './support/api';
import { ownOrigin } from './support/fresh';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('phoneCountries', browserName))
});
const sheet = (page: Page) => page.getByRole('dialog', { name: 'Новый заказ' });
const primary = (page: Page) => sheet(page).getByRole('combobox', { name: 'Телефон', exact: true });
const search = (page: Page) => page.getByRole('combobox', { name: 'Страна или код' });
const prefix = (where: Locator, name: RegExp) => where.getByRole('button', { name });

test.beforeEach(async ({ request }) => {
	expect((await request.patch('/api/v1/settings', { data: { phone_country: 'RU' } })).ok()).toBe(
		true
	);
});

async function intake(page: Page) {
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	await expect(primary(page)).toBeFocused();
}

async function paste(input: Locator, text: string) {
	await input.evaluate((node, text) => {
		const data = new DataTransfer();
		data.setData('text/plain', text);
		const event = new Event('paste', { bubbles: true, cancelable: true });
		Object.defineProperty(event, 'clipboardData', { value: data });
		node.dispatchEvent(event);
	}, text);
}

async function device(page: Page) {
	const form = sheet(page);
	await form.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
	await form.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
	await form.getByRole('combobox', { name: /^Модель/ }).fill(uniq('Модель'));
	await form.getByRole('textbox', { name: /^Неисправность/ }).fill('Нет звука');
}

async function accept(page: Page): Promise<Order> {
	const saved = page.waitForResponse(
		(r) => r.request().method() === 'POST' && r.url().endsWith('/api/v1/orders')
	);
	await sheet(page)
		.getByRole('button', { name: /^Принять(?:\s*(?:Ctrl|⌘)|$)/ })
		.click();
	const response = await saved;
	expect(response.ok()).toBe(true);
	await expect(sheet(page)).toBeHidden();
	return response.json();
}

test('ввод по цифре не снимает начальную восьмёрку второй раз', async ({ page }) => {
	await intake(page);
	const input = primary(page);
	await input.pressSequentially('889000000000');
	await input.press('Tab');
	await expect(input).toHaveValue('889000000000', { timeout: 1500 });
	await expect(input).toHaveAttribute('aria-invalid', 'true');
	await input.fill('');
	await input.pressSequentially('88005550143');
	await input.press('Tab');
	await expect(input).toHaveValue('800 555-01-43');
});

test('номер через 8, вставка +1, возврат к черновику, карточка и поиск второго номера', async ({
	page,
	request
}) => {
	await intake(page);
	const form = sheet(page);
	const number = uniqPhone();
	// Случайные цифры после 202 могут не принадлежать ни одному региону зоны +1.
	const us = '120255501' + uniqPhone().slice(-2);
	await expect(prefix(form, /Россия.*\+7/)).toBeVisible();
	await primary(page).pressSequentially('8' + number.slice(2));
	await form.getByRole('button', { name: '＋ номер' }).click();
	const second = form.getByRole('textbox', { name: 'Номер 2' });
	await expect(second).toBeFocused();
	await paste(second, '+' + us);
	await expect(prefix(form, /\+1\)/)).toBeVisible();
	await form.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Клиент'));
	await page.keyboard.press('Escape');
	await expect(form).toBeHidden();
	expect((await request.patch('/api/v1/settings', { data: { phone_country: 'BY' } })).ok()).toBe(
		true
	);
	await intake(page);
	await expect(prefix(form, /\+7/)).toBeVisible();
	await expect(prefix(form, /\+1\)/)).toBeVisible();
	await device(page);
	const order = await accept(page);
	const id = order.client_id;
	expect((await fetchClient(request, id)).phones).toMatchObject([
		{ phone: number.slice(1), country: 'RU' },
		{ phone: us, country: 'US' }
	]);
	await page.goto('/clients?client=' + id);
	const contacts = page.getByRole('region', { name: 'Контакты' });
	const extra = contacts.getByRole('textbox', { name: 'Номер 2' });
	await expect(prefix(contacts, /\+1\)/)).toBeVisible();
	const note = contacts.getByRole('textbox', { name: 'Пометка 2' });
	await note.fill('для связи');
	await note.press('Tab');
	await expect
		.poll(async () => (await fetchClient(request, id)).phones[1])
		.toEqual({ phone: us, country: 'US', note: 'для связи' });
	await extra.fill('+1 202 55');
	await note.focus();
	await expect(contacts.getByText(/Проверьте длину/)).toBeVisible();
	expect((await fetchClient(request, id)).phones[1]?.phone).toBe(us);
	await intake(page);
	await expect(prefix(form, /Беларусь.*\+375/)).toBeVisible();
	await paste(primary(page), '+' + us);
	const option = page.getByRole('option').filter({ hasText: '+1 202' });
	await expect(option).toBeVisible();
	await option.click();
	await expect(form.getByText(/для связи/)).toBeVisible();
});

test('выбор в общих настройках, ввод без кода и смена его только для одного заказа', async ({
	page,
	request
}) => {
	await page.goto('/settings/general');
	const setting = page.getByRole('button', { name: 'Телефонный код страны', exact: true });
	await expect(setting).toContainText('Россия (+7)');
	await setting.click();
	await search(page).fill('без префикса');
	await search(page).press('Enter');
	await expect
		.poll(async () => (await (await request.get('/api/v1/settings')).json()).phone_country)
		.toBe('none');
	await intake(page);
	await expect(prefix(sheet(page), /Без префикса/)).toBeVisible();
	const local = '0' + uniqPhone().slice(-9);
	await primary(page).fill(local);
	await device(page);
	const order = await accept(page);
	expect((await fetchClient(request, order.client_id)).phones).toEqual([
		{ phone: local, country: 'none', note: '' }
	]);
	await page.setViewportSize({ width: 320, height: 680 });
	await intake(page);
	const text = primary(page);
	await text.fill('290000000');
	await prefix(sheet(page), /Без префикса/).click();
	await expect(search(page)).toBeFocused();
	await search(page).press('Escape');
	await expect(text).toBeFocused();
	await prefix(sheet(page), /Без префикса/).click();
	await search(page).fill('375');
	const row = page.getByRole('option', { name: /Беларусь/ });
	await expect(row).toBeInViewport({ ratio: 0.98 });
	await row.click();
	await expect(text).toBeFocused();
	await expect(prefix(sheet(page), /\+375/)).toBeVisible();
	await device(page);
	const changed = await accept(page);
	expect((await fetchClient(request, changed.client_id)).phones[0]).toMatchObject({
		phone: '375290000000',
		country: 'BY'
	});
	await intake(page);
	await expect(prefix(sheet(page), /Без префикса/)).toBeVisible();
});

test.describe('Сенсорный экран', () => {
	test.use({ hasTouch: true, viewport: { width: 390, height: 812 } });
	test('проверяет неоднозначную вставку перед отправкой, принимает исправленный номер', async ({
		page,
		request
	}) => {
		await intake(page);
		const form = sheet(page);
		const input = primary(page);
		await prefix(form, /Россия.*\+7/).tap();
		await search(page).fill('Беларусь');
		await page.getByRole('option', { name: /Беларусь/ }).tap();
		await expect(input).toBeFocused();
		await input.fill('290000000');
		await paste(input, '+1 202 555 0143\n+7 900 000 00 00');
		await expect(form.getByText(/Введите один номер/)).toBeVisible();
		await device(page);
		const submit = form.getByRole('button', { name: /^Принять(?:\s*(?:Ctrl|⌘)|$)/ });
		if (await submit.isEnabled()) await submit.tap();
		await expect(form.getByText(/Введите один номер/)).toBeVisible();
		await paste(input, '+7 701 000 00 00');
		await expect(prefix(form, /Казахстан.*\+7/)).toBeVisible();
		const result = await accept(page);
		expect((await fetchClient(request, result.client_id)).phones).toEqual([
			{ phone: '77010000000', country: 'KZ', note: '' }
		]);
	});
});

test.describe('Читаемость телефонов', () => {
	test.use({ hasTouch: true });
	for (const [width, scale] of [
		[320, 1.5],
		[810, 0.9]
	] as const) {
		test(
			'дополнительный и сохранённый номера видны целиком при ширине ' + width,
			async ({ page }) => {
				await page.setViewportSize({ width, height: 810 });
				await page.addInitScript(
					(scale) => localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale })),
					scale
				);
				const fits = async (input: Locator) => {
					expect
						.soft(await input.evaluate((el) => el.scrollWidth - el.clientWidth))
						.toBeLessThanOrEqual(1);
				};
				await intake(page);
				await paste(primary(page), '+375 29 ' + uniqPhone().slice(-7));
				await sheet(page).getByRole('button', { name: '＋ номер' }).tap();
				const second = sheet(page).getByRole('textbox', { name: 'Номер 2' });
				await second.fill(uniqPhone());
				await primary(page).focus();
				await fits(primary(page));
				await fits(second);
				await device(page);
				const order = await accept(page);
				await page.goto('/clients?client=' + order.client_id);
				const contacts = page.getByRole('region', { name: 'Контакты' });
				await fits(contacts.getByRole('textbox', { name: 'Телефон', exact: true }));
				await fits(contacts.getByRole('textbox', { name: 'Номер 2' }));
			}
		);
	}
});

test('новая страна на втором рабочем месте применяется без перезагрузки и не меняет начатый номер', async ({
	page,
	request
}) => {
	const change = async (country: string) => {
		const response = await request.patch('/api/v1/settings', { data: { phone_country: country } });
		expect(response.ok()).toBe(true);
	};
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await change('none');
	await page.keyboard.press('n');
	const form = sheet(page);
	await expect(prefix(form, /Без префикса/)).toBeVisible({ timeout: 2000 });
	await primary(page).fill('0202555014');
	await change('BY');
	await form.getByRole('button', { name: '＋ номер' }).click();
	await expect(prefix(form, /Беларусь.*\+375/)).toBeVisible({ timeout: 2000 });
	await expect(primary(page)).toHaveValue('0202555014');
	await expect(prefix(form, /Без префикса/)).toBeVisible();
	await form.getByRole('textbox', { name: 'Номер 2' }).fill('290000000');
	await device(page);
	const order = await accept(page);
	const client = await fetchClient(request, order.client_id);
	expect(client.phones).toMatchObject([
		{ phone: '0202555014', country: 'none' },
		{ phone: '375290000000', country: 'BY' }
	]);
	await page.goto('/clients?client=' + client.id);
	const contacts = page.getByRole('region', { name: 'Контакты' });
	await expect(contacts.getByRole('textbox', { name: 'Телефон' })).toBeVisible();
	await change('IT');
	await contacts.getByRole('button', { name: '＋ номер' }).click();
	await expect(prefix(contacts, /Италия.*\+39/)).toBeVisible({ timeout: 2000 });
	await expect(prefix(contacts, /Беларусь.*\+375/)).toBeVisible();
});

test('выход по Escape из номера ждёт сохранения и оставляет карточку при отказе', async ({
	page,
	request
}) => {
	const c = await createClient(request);
	await page.goto('/clients?client=' + c.id);
	const contacts = page.getByRole('region', { name: 'Контакты' });
	const input = contacts.getByRole('textbox', { name: 'Телефон', exact: true });
	const match = (url: URL) => url.pathname === '/api/v1/clients/' + c.id;
	await page.route(match, (route) =>
		route.request().method() === 'PATCH'
			? route.fulfill({
					status: 422,
					json: {
						code: 'validation',
						message: 'Ошибка проверки',
						fields: [{ field: 'phones', code: 'invalid' }]
					}
				})
			: route.fallback()
	);
	await input.fill('+1 202 555-0143');
	await input.press('Escape');
	await expect(contacts.getByText(/Проверьте номер и код страны/)).toBeVisible({ timeout: 2500 });
	await expect(input).toHaveValue('202 555-0143');
	expect((await fetchClient(request, c.id)).phones).toEqual(c.phones);
	await page.unroute(match);
	await input.fill('+375 29 000 00 00');
	await input.press('Escape');
	await expect(contacts).toBeHidden();
	expect((await fetchClient(request, c.id)).phones[0]).toMatchObject({
		phone: '375290000000',
		country: 'BY'
	});
});

test('переход назад прямо из телефона сохраняет номер клиента', async ({ page, request }) => {
	const c = await createClient(request);
	await page.goto('/orders');
	await page
		.getByRole('navigation', { name: 'Разделы' })
		.getByRole('link', { name: 'Клиенты' })
		.click();
	const grid = page.getByRole('grid', { name: 'Клиенты' });
	await grid.getByText(c.full_name, { exact: true }).click();
	const input = page
		.getByRole('region', { name: 'Контакты' })
		.getByRole('textbox', { name: 'Телефон', exact: true });
	await input.fill('+39 06 123456');
	await page.goBack();
	await expect(page).toHaveURL(/\/orders$/);
	await expect
		.poll(async () => (await fetchClient(request, c.id)).phones[0], { timeout: 2500 })
		.toMatchObject({ phone: '3906123456', country: 'IT' });
});
