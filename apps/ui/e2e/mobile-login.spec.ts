import { expect, test as base, type Page } from '@playwright/test';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD, sessionToken } from './support/api';
import { adminOrigin } from './support/fresh';
import { emulateHost, readLink, withLanPhone, type LanOptions } from './support/mobile';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(adminOrigin('mobile', browserName))
});

async function invite(page: Page, http?: LanOptions) {
	await page.goto('/settings/network');
	await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await page.getByRole('button', { name: 'Войти' }).click();
	const connect = page.getByRole('button', { name: 'Подключить телефон' });
	await expect(connect).toBeVisible();
	await emulateHost(page, http);
	await connect.click();
	const dialog = page.getByRole('dialog');
	const link = await readLink(dialog.getByRole('img', { name: 'QR-код для входа' }));
	const pin = await dialog.getByText(/^\d{6}$/).innerText();
	return { link, pin, connect };
}

test('QR для входа по HTTP сохраняет порт и открывает сеанс только во вкладке', async ({
	page,
	browser
}) => {
	const { link, pin } = await invite(page, { port: 8080, photos_only: false });
	expect(link.href).toMatch(/^http:\/\/192\.168\.10\.2:8080\/pair#[a-f0-9]{64}$/);
	await withLanPhone(browser, page, link, async (phone) => {
		await expect(phone).toHaveURL(link.origin + '/pair');
		await expect(phone.getByText(/без шифрования/)).toBeVisible();
		await expect(
			phone.getByRole('checkbox', { name: 'Запомнить на этом устройстве' })
		).not.toBeChecked();
		await phone.getByLabel('Код с компьютера').fill(pin);
		await phone.getByRole('button', { name: 'Войти', exact: true }).tap();
		await expect(phone).toHaveURL(link.origin + '/orders');
		await expect(phone.getByRole('button', { name: 'Ещё', exact: true })).toBeVisible();
		expect(await sessionToken(phone)).toBeTruthy();
		expect(await phone.evaluate(() => localStorage.getItem('mw.session'))).toBeNull();
	});
});

test('Вход по QR с телефона одноразовый, сеансы телефона и компьютера независимы', async ({
	page,
	browser,
	baseURL
}) => {
	const { link, pin, connect } = await invite(page);
	expect(link.href).toMatch(/^https:\/\/192\.0\.2\.1:8443\/pair#[a-f0-9]{64}$/);
	const context = await browser.newContext({
		baseURL,
		viewport: { width: 360, height: 720 },
		hasTouch: true
	});
	try {
		const phone = await context.newPage();
		async function enter() {
			await phone.goto(link.pathname + link.hash);
			await expect(phone).toHaveURL(/\/pair$/);
			await phone.getByLabel('Код с компьютера').fill(pin);
			await phone.getByRole('button', { name: 'Войти', exact: true }).tap();
		}
		await enter();
		await expect(phone).toHaveURL(/\/orders$/);
		const token = await sessionToken(phone);
		expect(token).toBeTruthy();
		expect(token).not.toBe(await sessionToken(page));
		await phone.reload();
		const more = phone.getByRole('button', { name: 'Ещё', exact: true });
		await expect(more).toBeVisible();
		expect(await sessionToken(phone)).toBe(token);
		const manifest = await context.request.get('/manifest.webmanifest');
		expect(manifest.headers()['content-type']).toContain('json');
		expect(await manifest.json()).toMatchObject({ start_url: '/orders', display: 'standalone' });
		await more.tap();
		await phone.getByRole('button', { name: 'Выйти' }).tap();
		await expect(phone).toHaveURL(/\/login$/);
		await enter();
		await expect(phone.getByText(/Не удалось войти/)).toBeVisible();
		expect(await sessionToken(phone)).toBeNull();
		await page.reload();
		await expect(connect).toBeVisible();
	} finally {
		await context.close();
	}
});
