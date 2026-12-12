import { expect, test as base, type BrowserContext, type Page } from '@playwright/test';
import type { MobileTicket } from '$api/MobileTicket';
import type { Order } from '$api/Order';
import {
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	sessionToken,
	tinyPng,
	uniq,
	uniqPhone
} from './support/api';
import { adminOrigin } from './support/fresh';
import { emulateHost } from './support/mobile';

const test = base.extend<{ phoneWindow: BrowserContext }>({
	baseURL: async ({ browserName }, use) => use(adminOrigin('mobile', browserName)),
	phoneWindow: async ({ browser, baseURL }, use) => {
		const phone = await browser.newContext({ baseURL, viewport: { width: 360, height: 740 } });
		await use(phone);
		await phone.close();
	}
});

const intake = (pc: Page) => pc.getByRole('dialog', { name: 'Новый заказ' });
const connection = (pc: Page) => pc.getByRole('dialog', { name: 'Снять телефоном' });
const tiles = (pc: Page) => pc.getByRole('button', { name: /^Открыть фото/ });

test.beforeEach(async ({ page }) => {
	await page.goto('/login');
	await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const form = intake(page);
	await form.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	await form.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Приём'));
	await form.getByRole('combobox', { name: /^Тип устройства/ }).fill('Смартфон');
	await form.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
	await form.getByRole('combobox', { name: /^Модель/ }).fill(uniq('Модель'));
	await form.getByRole('textbox', { name: /^Неисправность/ }).fill('Не заряжается');
});

async function pair(pc: Page, context: BrowserContext, kind: 'order' | 'draft') {
	await emulateHost(pc);
	const issued = pc.waitForResponse('**/api/v1/mobile/tickets');
	if (kind === 'draft') {
		await intake(pc).getByRole('button', { name: 'Снять телефоном' }).click();
	} else {
		await pc.getByRole('button', { name: 'Добавить фото' }).click();
		await pc.getByRole('menuitem', { name: 'Снять телефоном' }).click();
	}
	await expect(connection(pc).getByRole('img', { name: 'QR-код для съёмки' })).toBeVisible();
	const ticket: MobileTicket = await (await issued).json();
	const phone = await context.newPage();
	await phone.goto('/capture#' + ticket.code);
	await expect(phone.getByRole('button', { name: 'Снять фото' })).toBeVisible();
	await expect(phone).toHaveURL(/\/capture$/);
	expect(await sessionToken(phone)).toBeNull();
	expect(await phone.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
	return phone;
}

async function choose(phone: Page, seed: number) {
	await phone.getByLabel('Файл снимка').setInputFiles({
		name: uniq('phone') + '.png',
		mimeType: 'image/png',
		buffer: tinyPng(seed)
	});
}

async function disconnect(pc: Page) {
	const revoked = pc.waitForResponse('**/api/v1/mobile/revoke');
	await connection(pc).getByRole('button', { name: 'Готово' }).click();
	expect((await revoked).status()).toBe(204);
	await expect(connection(pc)).toBeHidden();
}

async function accept(pc: Page) {
	const created = pc.waitForResponse(
		(response) =>
			response.request().method() === 'POST' && response.url().endsWith('/api/v1/orders')
	);
	await intake(pc)
		.getByRole('button', { name: /^Принять/ })
		.click();
	const order: Order = await (await created).json();
	await expect(intake(pc)).toBeHidden();
	return order.id;
}

test('фото с телефона сразу видны в приёме и в созданном заказе, закрытие QR отзывает доступ', async ({
	page,
	browserName,
	phoneWindow
}) => {
	const phone = await pair(page, phoneWindow, 'draft');
	await choose(phone, 1);
	await expect(phone.getByText('Отправлено фото: 1 из 10')).toBeVisible();
	await expect(connection(page).getByText('Фото в форме: 1')).toBeVisible();
	if (browserName === 'chromium') {
		await phone.getByRole('button', { name: 'Снять ещё' }).click();
		const camera = phone.getByRole('dialog', { name: 'Камера' });
		await expect
			.poll(() => camera.locator('video').evaluate((v: HTMLVideoElement) => v.readyState >= 2))
			.toBe(true);
		await camera.getByRole('button', { name: 'Снять', exact: true }).click();
	} else {
		await choose(phone, 2);
	}
	await expect(phone.getByText('Отправлено фото: 2 из 10')).toBeVisible();
	await expect(connection(page).getByText('Фото в форме: 2')).toBeVisible();
	await disconnect(page);
	await expect(tiles(page)).toHaveCount(2);
	await choose(phone, 3);
	await expect(phone.getByText(/Отсканируйте новый QR-код/)).toBeVisible();
	const id = await accept(page);
	await page.goto('/orders/' + id);
	await expect(tiles(page)).toHaveCount(2);
	const again = await pair(page, phoneWindow, 'order');
	await choose(again, 4);
	await expect(connection(page).getByText('Фото в форме: 3')).toBeVisible();
	await disconnect(page);
	await expect(tiles(page)).toHaveCount(3);
	await page.reload();
	await expect(tiles(page)).toHaveCount(3);
});

test('принять можно до ответа на обновление галереи, отправленный снимок не теряется', async ({
	page,
	phoneWindow
}) => {
	const phone = await pair(page, phoneWindow, 'draft');
	await page.route('**/api/v1/intake-drafts/*/attachments', () => {});
	await choose(phone, 5);
	await expect(phone.getByText('Отправлено фото: 1 из 10')).toBeVisible();
	await disconnect(page);
	await expect(tiles(page)).toHaveCount(0);
	const id = await accept(page);
	await page.unrouteAll({ behavior: 'ignoreErrors' });
	await page.goto('/orders/' + id);
	await expect(tiles(page)).toHaveCount(1);
});
