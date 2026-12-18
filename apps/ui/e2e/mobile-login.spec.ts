import { readFile } from 'node:fs/promises';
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
	const dialog = page.getByRole('dialog', { name: 'Подключить телефон' });
	const qr = dialog.getByRole('img', { name: 'QR-код для входа' });
	const digits = dialog.getByText(/^\d{3}–\d{3}$/);
	const timer = dialog.getByText(/^Осталось \d+:\d{2}$/);
	const link = await readLink(qr);
	const pin = await digits.innerText();
	async function expectPending() {
		await expect(qr).toBeVisible();
		await expect(digits).toBeVisible();
		await expect(timer).toBeVisible();
	}
	async function closeConnected() {
		await expect(dialog.getByText('Телефон подключён', { exact: true })).toBeVisible();
		await expect(qr).toBeHidden();
		await expect(digits).toBeHidden();
		await expect(timer).toBeHidden();
		await dialog.getByRole('button', { name: 'Закрыть' }).first().click();
		await expect(dialog).toBeHidden();
	}
	return { link, pin, connect, expectPending, closeConnected };
}

test('QR для входа по HTTP сохраняет порт и открывает сеанс только во вкладке', async ({
	page,
	browser
}) => {
	const { link, pin, expectPending, closeConnected } = await invite(page, {
		port: 8080,
		photos_only: false
	});
	expect(link.href).toMatch(/^http:\/\/192\.168\.10\.2:8080\/pair#[a-f0-9]{64}$/);
	await withLanPhone(browser, page, link, async (phone) => {
		await expect(phone).toHaveURL(link.origin + '/pair');
		await expect(phone.getByText(/без шифрования/)).toBeVisible();
		await expect(
			phone.getByRole('checkbox', { name: 'Запомнить на этом устройстве' })
		).not.toBeChecked();
		await expectPending();
		await phone.getByLabel('Код с компьютера').fill(pin.replace('–', ' '));
		await phone.getByRole('button', { name: 'Войти', exact: true }).tap();
		await expect(phone).toHaveURL(link.origin + '/orders');
		await closeConnected();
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
	const { link, pin, connect, expectPending, closeConnected } = await invite(page);
	expect(link.href).toMatch(/^https:\/\/192\.0\.2\.1:8443\/pair#[a-f0-9]{64}$/);
	const context = await browser.newContext({
		baseURL,
		viewport: { width: 360, height: 720 },
		hasTouch: true
	});
	try {
		const phone = await context.newPage();
		async function enter(attempt: 'first' | 'repeat') {
			await phone.goto(link.pathname + link.hash);
			await expect(phone).toHaveURL(/\/pair$/);
			if (attempt === 'first') await expectPending();
			await phone.getByLabel('Код с компьютера').fill(pin);
			await phone.getByRole('button', { name: 'Войти', exact: true }).tap();
		}
		await enter('first');
		await expect(phone).toHaveURL(/\/orders$/);
		await closeConnected();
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
		await enter('repeat');
		await expect(phone.getByText(/Не удалось войти/)).toBeVisible();
		expect(await sessionToken(phone)).toBeNull();
		await page.reload();
		await expect(connect).toBeVisible();
	} finally {
		await context.close();
	}
});

test('после неверного PIN новый QR работает в той же вкладке телефона', async ({
	page,
	browser,
	baseURL
}) => {
	const { link, pin, expectPending, closeConnected } = await invite(page);
	const phone = await browser.newPage({ baseURL, viewport: { width: 360, height: 720 } });
	try {
		const field = phone.getByLabel('Код с компьютера');
		const enter = phone.getByRole('button', { name: 'Войти', exact: true });
		await phone.goto(link.pathname + link.hash);
		await field.fill(pin === '000–000' ? '111–111' : '000–000');
		await enter.click();
		await expect(phone.getByText(/Не удалось войти/)).toBeVisible();
		const dialog = page.getByRole('dialog', { name: 'Подключить телефон' });
		await expect(dialog.getByText(/QR-код больше не действует/)).toBeVisible();
		await expect(dialog.getByText('Телефон подключён')).toBeHidden();
		await dialog.getByRole('button', { name: 'Новый QR-код' }).click();
		const next = await readLink(dialog.getByRole('img', { name: 'QR-код для входа' }));
		await phone.goto(next.pathname + next.hash);
		await expect(phone).toHaveURL(/\/pair$/);
		await expect(field).toHaveValue('');
		await expectPending();
		await field.fill(await dialog.getByText(/^\d{3}–\d{3}$/).innerText());
		await enter.click();
		await expect(phone).toHaveURL(/\/orders$/);
		await closeConnected();
	} finally {
		await phone.close();
	}
});

test('проверка с телефона и сохранение журнала не расходуют приглашение', async ({
	page,
	browser
}) => {
	const { link, pin, expectPending, closeConnected } = await invite(page, {
		port: 8080,
		photos_only: false
	});
	const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
	await click('Не получается подключиться?');
	await click('Страница долго загружается');
	await click('Проверить связь с телефона');
	const check = await readLink(page.getByRole('img', { name: 'QR-код для проверки связи' }));
	expect(check.href).toBe(link.origin + '/pair?check=1');
	await withLanPhone(browser, page, check, async (phone) => {
		await expect(phone.getByRole('heading', { name: 'Страница открылась' })).toBeVisible();
		const requests: string[] = [];
		phone.on('request', (req) => {
			const path = new URL(req.url()).pathname;
			if (path.startsWith('/api/')) requests.push(path);
		});
		await phone.reload();
		await expect(phone.getByRole('heading', { name: 'Страница открылась' })).toBeVisible();
		expect(requests).toEqual([]);
		await expect(phone.getByLabel('Код с компьютера')).toHaveCount(0);
		expect(await sessionToken(phone)).toBeNull();
		await click('Страница открылась');
		await expect(page.getByText('Телефон подключён', { exact: true })).toHaveCount(0);
		await click('Журнал для поддержки');
		const journal = page.getByRole('dialog', { name: 'Журнал для поддержки' });
		await expect(journal.getByRole('button', { name: 'Сохранить журнал (.txt)' })).toBeEnabled();
		const preview = await journal.getByLabel('Содержимое файла').inputValue();
		const downloading = page.waitForEvent('download');
		await click('Сохранить журнал (.txt)');
		const download = await downloading;
		expect(download.suggestedFilename()).toMatch(/\.txt$/);
		const text = await readFile(await download.path(), 'utf8');
		expect(text).toBe(preview);
		expect(text).toContain('Пользователь подтвердил открытие проверочной страницы');
		expect(text).toContain('Вход · HTTP · порт 8080');
		expect(text).toContain(link.hostname);
		expect(text).toContain('Формат 2');
		expect(text).toContain('Все разделы · Вся история');
		expect(text).toMatch(/личные данные.*Не пересылайте/);
		expect(text).not.toContain('Подтверждён вход с телефона');
		const session = await sessionToken(page);
		expect(session).toBeTruthy();
		for (const secret of [
			session!,
			link.hash.slice(1),
			pin,
			pin.replace('–', ''),
			E2E_ADMIN_LOGIN,
			E2E_ADMIN_PASSWORD
		]) {
			expect(text).not.toContain(secret);
		}
		await journal.getByRole('button', { name: 'Закрыть', exact: true }).first().click();
		await click('Вернуться к QR-коду');
		await expectPending();
		expect((await readLink(page.getByRole('img', { name: 'QR-код для входа' }))).href).toBe(
			link.href
		);
		await phone.goto(link.href);
		await phone.getByLabel('Код с компьютера').fill(pin);
		await phone.getByRole('button', { name: 'Войти', exact: true }).tap();
		await expect(phone).toHaveURL(link.origin + '/orders');
		await closeConnected();
	});
});
