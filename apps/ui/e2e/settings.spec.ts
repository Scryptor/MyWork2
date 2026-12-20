import { readFile } from 'node:fs/promises';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import type { AppSettings } from '$api/AppSettings';
import type { AboutInfo } from '$api/AboutInfo';
import type { ServerInfo } from '$api/ServerInfo';
import {
	createOrder,
	patchOrder,
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	sessionToken,
	uniq
} from './support/api';

// «Настройки»: «Внешний вид» is kept on this computer and applies at once; «Общие», «Заказы» and «О программе»
// are the server's and are saved as they are edited.

test.use({ screen: { width: 1280, height: 720 }, viewport: { width: 1280, height: 720 } });

async function mod(page: Page): Promise<'Meta' | 'Control'> {
	const mac = await page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));
	return mac ? 'Meta' : 'Control';
}

const html = (page: Page) => page.locator('html');
const toastsOf = (page: Page) => page.getByRole('status', { name: 'Уведомления' });

async function openAppearance(page: Page) {
	await page.goto('/orders');
	await page
		.getByRole('navigation', { name: 'Разделы' })
		.getByRole('link', { name: 'Настройки' })
		.click();
	await expect(page).toHaveURL(/\/settings\/general$/);
	await page
		.getByRole('navigation', { name: 'Разделы настроек' })
		.getByRole('link', { name: 'Внешний вид' })
		.click();
	await expect(page).toHaveURL(/\/settings\/appearance$/);
}

test('«Настройки» opened by its address goes on to «Общие»', async ({ page }) => {
	await page.goto('/settings');
	await expect(page).toHaveURL(/\/settings\/general$/);
	await expect(page.getByRole('heading', { name: 'Общие' })).toBeVisible();
	// Replaced, not pushed: «Назад» does not return to the address that only redirects.
	await page.goto('/orders');
	await page.goto('/settings');
	await expect(page).toHaveURL(/\/settings\/general$/);
	await page.goBack();
	await expect(page).toHaveURL(/\/orders$/);
});

test('«Настройки» in the menu opens «Общие»; the subsections are in order', async ({ page }) => {
	await page.goto('/orders');
	await page
		.getByRole('navigation', { name: 'Разделы' })
		.getByRole('link', { name: 'Настройки' })
		.click();
	const sections = page.getByRole('navigation', { name: 'Разделы настроек' });
	await expect(sections.getByRole('link')).toHaveText([
		'Общие',
		'Внешний вид',
		'Горячие клавиши',
		'Заказы',
		'Чек-листы',
		'Документы и реквизиты',
		'Печать',
		'Справочники',
		'Статусы',
		'Точки',
		'Пользователи',
		'Роли',
		'Импорт из MyWork 2',
		'Резервные копии',
		'Сеть',
		'О программе'
	]);
	await expect(sections.getByRole('link', { name: 'Общие' })).toHaveAttribute(
		'aria-current',
		'page'
	);
});

test('«Настройки» opens «Внешний вид» from its subsection', async ({ page }) => {
	await openAppearance(page);
	await expect(page.getByRole('heading', { name: 'Внешний вид' })).toBeVisible();
	await expect(page.getByText('Только на этом компьютере')).toBeVisible();
	await expect(
		page.getByRole('navigation', { name: 'Разделы настроек' }).getByRole('link', {
			name: 'Внешний вид'
		})
	).toHaveAttribute('aria-current', 'page');
});

test('theme and size apply at once and survive a reload', async ({ page }) => {
	await openAppearance(page);
	await page.getByRole('radio', { name: 'Тёмная' }).check({ force: true });
	await expect(html(page)).toHaveAttribute('data-theme', 'dark');
	await page.getByRole('radio', { name: '125 %' }).check({ force: true });
	await expect(html(page)).toHaveCSS('font-size', '20px');
	await page.reload();
	await expect(html(page)).toHaveAttribute('data-theme', 'dark');
	await expect(html(page)).toHaveCSS('font-size', '20px');
	await expect(page.getByRole('radio', { name: '125 %' })).toBeChecked();
});

test('«Авто» follows the screen and says so', async ({ page }) => {
	await openAppearance(page);
	await page.getByRole('radio', { name: '150 %' }).check({ force: true });
	await page.getByRole('radio', { name: 'Авто' }).check({ force: true });
	await expect(html(page)).toHaveCSS('font-size', '16px');
	await expect(page.getByText('Подбирается по экрану: сейчас 100 %')).toBeVisible();
});

test('size keys work in a field, stop at the end, and 0 returns to auto', async ({ page }) => {
	await page.goto('/orders');
	await page.getByRole('searchbox', { name: 'Фильтр списка' }).focus();
	const m = await mod(page);
	await page.keyboard.press(`${m}+Equal`);
	await expect(html(page)).toHaveCSS('font-size', '17.6px');
	await expect(toastsOf(page).getByText('Размер 110 %')).toBeVisible();
	await page.keyboard.press(`${m}+0`);
	await expect(html(page)).toHaveCSS('font-size', '16px');
	await expect(toastsOf(page).getByText('Размер: авто (100 %)')).toBeVisible();
	for (let i = 0; i < 5; i++) await page.keyboard.press(`${m}+Equal`);
	await expect(html(page)).toHaveCSS('font-size', '24px');
	await page.keyboard.press(`${m}+Equal`);
	await expect(html(page)).toHaveCSS('font-size', '24px');
	await page.keyboard.press(`${m}+Minus`);
	await expect(html(page)).toHaveCSS('font-size', '20px');
});

test('size keys work over the open intake, in its phone field; Shift does not matter', async ({
	page
}) => {
	await page.goto('/orders');
	await expect(page.getByRole('grid', { name: 'Заказы' })).toBeVisible();
	await page.keyboard.press('n');
	const sheet = page.getByRole('dialog', { name: 'Новый заказ' });
	const phone = sheet.getByRole('combobox', { name: 'Телефон', exact: true });
	await expect(phone).toBeFocused();
	const m = await mod(page);
	await page.keyboard.press(`${m}+Equal`);
	await expect(html(page)).toHaveCSS('font-size', '17.6px');
	await expect(toastsOf(page).getByText('Размер 110 %')).toBeVisible();
	await page.keyboard.press(`${m}+Shift+Minus`);
	await expect(html(page)).toHaveCSS('font-size', '16px');
	// The new size toast replaces the old one.
	await expect(toastsOf(page).getByText('Размер 100 %')).toBeVisible();
	await expect(toastsOf(page).getByText('Размер 110 %')).toHaveCount(0);
	await expect(sheet).toBeVisible();
	await expect(phone).toBeFocused();
	await expect(phone).toHaveValue('');
});

test.describe('4K', () => {
	test.use({ screen: { width: 3840, height: 2160 }, viewport: { width: 1920, height: 1010 } });

	test('at the largest size «Авто» stays «Авто»', async ({ page }) => {
		await openAppearance(page);
		await expect(page.getByText('Подбирается по экрану: сейчас 150 %')).toBeVisible();
		await expect(html(page)).toHaveCSS('font-size', '24px');
		await page.keyboard.press(`${await mod(page)}+Equal`);
		await expect(toastsOf(page).getByText('Размер: авто (150 %)')).toBeVisible();
		await expect(html(page)).toHaveCSS('font-size', '24px');
		await expect(page.getByRole('radio', { name: 'Авто' })).toBeChecked();
	});
});

test('compact density makes table rows 28px', async ({ page, request }) => {
	const label = uniq('Плот');
	await createOrder(request, { clientName: label });
	await openAppearance(page);
	await page.getByRole('radio', { name: 'Компактная' }).check({ force: true });
	await page
		.getByRole('navigation', { name: 'Разделы', exact: true })
		.getByRole('link', { name: 'Заказы' })
		.click();
	const row = page
		.getByRole('grid', { name: 'Заказы' })
		.getByRole('row')
		.filter({ hasText: label });
	await expect(row).toBeVisible();
	const box = await row.boundingBox();
	expect(Math.round(box!.height)).toBe(28);
});

test('Ctrl F «Внешний вид» opens the section', async ({ page }) => {
	await page.goto('/orders');
	await expect(page.getByRole('grid', { name: 'Заказы' })).toBeVisible();
	await page.keyboard.press(`${await mod(page)}+KeyF`);
	const dialog = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await dialog.getByRole('combobox').fill('Внешний вид');
	await dialog.getByRole('option', { name: /Внешний вид/ }).click();
	await expect(page).toHaveURL(/\/settings\/appearance$/);
});

test.describe('phone', () => {
	test.use({ viewport: { width: 390, height: 800 }, screen: { width: 390, height: 800 } });

	test('«Ещё» leads to «Настройки»: the list, then the section with «←»', async ({ page }) => {
		await page.goto('/orders');
		await page.getByRole('button', { name: 'Ещё', exact: true }).click();
		await page
			.getByRole('dialog', { name: 'Ещё' })
			.getByRole('link', { name: 'Настройки' })
			.click();
		await expect(page).toHaveURL(/\/settings$/);
		await page.getByRole('link', { name: 'Внешний вид' }).click();
		await page.getByRole('radio', { name: 'Тёмная' }).check({ force: true });
		await expect(html(page)).toHaveAttribute('data-theme', 'dark');
		await page.getByRole('link', { name: 'Настройки' }).click();
		await expect(page).toHaveURL(/\/settings$/);
	});

	test('a phone widened on «Настройки» lands on «Общие»', async ({ page }) => {
		await page.goto('/settings');
		await expect(
			page.getByRole('navigation', { name: 'Разделы настроек' }).getByRole('link', {
				name: 'Внешний вид'
			})
		).toBeVisible();
		await expect(page).toHaveURL(/\/settings$/);
		await page.setViewportSize({ width: 1280, height: 720 });
		await expect(page).toHaveURL(/\/settings\/general$/);
		await expect(page.getByRole('heading', { name: 'Общие' })).toBeVisible();
	});

	test('«Размер» is a list: six sizes do not fit a phone in a row', async ({ page }) => {
		await page.goto('/settings/appearance');
		const size = page.getByRole('combobox', { name: 'Размер' });
		await expect(size).toContainText('Авто');
		await expect(page.getByText('Подбирается по экрану: сейчас 100 %')).toBeVisible();
		await size.click();
		await page.getByRole('option', { name: '110 %' }).click();
		await expect(html(page)).toHaveCSS('font-size', '17.6px');
		await expect(size).toContainText('110 %');
		await expect(page.getByText('Подбирается по экрану')).toHaveCount(0);
	});
});

// Изменение названия сервиса проверяем в settings-documents на отдельной базе.
const settingsSaved = (page: Page) =>
	page.waitForResponse(
		(r) => r.url().endsWith('/api/v1/settings') && r.request().method() === 'PATCH'
	);

async function currentSettings(request: APIRequestContext): Promise<AppSettings> {
	const response = await request.get('/api/v1/settings');
	expect(response.ok()).toBe(true);
	return (await response.json()) as AppSettings;
}

test.describe('server settings', () => {
	test('a saved setting does not bring back the closed import notice', async ({
		page,
		request
	}) => {
		const message = 'Перенос прерван при копировании файлов';
		await page.route('**/api/v1/auth/me', async (route) => {
			const response = await route.fetch();
			await route.fulfill({
				response,
				json: {
					...(await response.json()),
					interrupted_import: { stage: 'placing', percent: 75, error: message, import_id: 17 }
				}
			});
		});
		let settings = await currentSettings(request);
		const days = settings.diagnostics_overdue_days === 5 ? 6 : 5;
		await page.route('**/api/v1/settings', async (route) => {
			if (route.request().method() === 'PATCH') {
				settings = { ...settings, ...route.request().postDataJSON() };
			}
			await route.fulfill({ json: settings });
		});
		await page.goto('/settings/orders');
		const notice = toastsOf(page).getByText(message);
		await expect(notice).toBeVisible();
		await toastsOf(page).getByRole('button', { name: 'Закрыть', exact: true }).click();
		await expect(notice).toHaveCount(0);
		const saved = settingsSaved(page);
		const refreshed = page.waitForResponse(
			(r) => r.url().endsWith('/api/v1/settings') && r.request().method() === 'GET'
		);
		const field = page.getByRole('textbox', { name: 'Долгая диагностика, дней' });
		await field.fill(String(days));
		await field.blur();
		expect((await saved).ok()).toBe(true);
		expect((await refreshed).ok()).toBe(true);
		await expect(page.getByText('Сохранено', { exact: true })).toBeVisible();
		expect(settings.diagnostics_overdue_days).toBe(days);
		await expect(notice).toHaveCount(0);
	});

	// The time zone moves the clock of every test on the server: the save is answered here, the server's
	// zone stays as it is.
	test('«Часовой пояс» is a list with «Россия» first; another zone is chosen and saved', async ({
		page
	}) => {
		let patched: Partial<AppSettings> = {};
		const sent: unknown[] = [];
		await page.route('**/api/v1/settings', async (route) => {
			const patch = route.request().method() === 'PATCH';
			if (patch) {
				const body = route.request().postDataJSON() as Partial<AppSettings>;
				sent.push(body);
				patched = { ...patched, ...body };
			}
			// What the server has, with what was «saved» here on top.
			const response = patch ? await page.request.get('/api/v1/settings') : await route.fetch();
			const json = { ...((await response.json()) as AppSettings), ...patched };
			await route.fulfill({ response, json });
		});
		await page.goto('/settings/general');
		const zone = page.getByRole('combobox', { name: 'Часовой пояс' });
		await expect(zone).toBeEnabled();
		await zone.click();
		const list = page.getByRole('listbox');
		const groups = list.getByRole('group');
		await expect(groups.first()).toHaveAccessibleName('Россия');
		await expect(
			list.getByRole('group', { name: 'Европа' }).getByRole('option', {
				name: /— Europe\/Berlin$/
			})
		).toHaveText(/^Центральная Европа, .* \(UTC\+0[12]:00\) — Europe\/Berlin$/);
		await list.getByRole('option', { name: 'Самара (UTC+04:00)', exact: true }).click();
		await expect(list).toBeHidden();
		await expect(zone).toHaveText('Самара (UTC+04:00)');
		await expect.poll(() => sent).toEqual([{ timezone: 'Europe/Samara' }]);
		await page.reload();
		await expect(page.getByRole('combobox', { name: 'Часовой пояс' })).toHaveText(
			'Самара (UTC+04:00)'
		);
	});

	test('«Долгая диагностика, дней» 0 is a mistake under the field and is not kept', async ({
		page,
		request
	}) => {
		const before = (await currentSettings(request)).diagnostics_overdue_days;
		await page.goto('/settings/orders');
		const field = page.getByRole('textbox', { name: 'Долгая диагностика, дней' });
		await expect(field).toHaveValue(String(before));
		await field.fill('0');
		await expect(page.getByText('От 1 до 365')).toBeVisible();
		await expect(field).toHaveAttribute('aria-invalid', 'true');
		await page.reload();
		await expect(page.getByRole('textbox', { name: 'Долгая диагностика, дней' })).toHaveValue(
			String(before)
		);
		expect((await currentSettings(request)).diagnostics_overdue_days).toBe(before);
	});

	test('an empty «Валюта» is «Обязательное поле» and the currency stays', async ({
		page,
		request
	}) => {
		const before = (await currentSettings(request)).currency_symbol;
		await page.goto('/settings/general');
		const field = page.getByRole('textbox', { name: 'Валюта' });
		await expect(field).toHaveValue(before);
		await field.fill('');
		await expect(page.getByText('Обязательное поле')).toBeVisible();
		await page.reload();
		await expect(page.getByRole('textbox', { name: 'Валюта' })).toHaveValue(before);
	});

	// The currency is the one setting every other spec of the shared server shows (amounts in the lists and
	// panels): so the server keeps its «₽» and this page's settings come from here. Only the symbol the
	// «Валюта» field saves is held back; everything else is the real settings.
	test('«Валюта» $ puts $ on the amounts of the order panel, ₽ puts them back', async ({
		page,
		request
	}) => {
		let symbol: string | null = null;
		// Every PATCH of the settings is answered here and never reaches the server, on purpose: what the page
		// saves besides the symbol (nothing, in this test) would change the settings of every other spec.
		await page.route('**/api/v1/settings', async (route) => {
			const method = route.request().method();
			if (method === 'PATCH') {
				const sent = route.request().postDataJSON() as { currency_symbol?: string };
				if (sent.currency_symbol !== undefined) symbol = sent.currency_symbol;
			} else if (method !== 'GET') {
				await route.continue();
				return;
			}
			const real = await currentSettings(request);
			await route.fulfill({
				json: { ...real, currency_symbol: symbol ?? real.currency_symbol }
			});
		});
		const m = uniq('M');
		const created = await createOrder(request, { model: m, prepayment: 50000 });
		const o = await patchOrder(request, created.id, { final_price: 350000 });

		const currency = () => page.getByRole('textbox', { name: 'Валюта' });
		await page.goto('/settings/general');
		await expect(currency()).toHaveValue('₽');
		let saved = settingsSaved(page);
		await currency().fill('$');
		await saved;

		await page.goto(`/orders?q=${encodeURIComponent(m)}&chips=all`);
		const row = page
			.getByRole('grid', { name: 'Заказы' })
			.getByRole('row')
			.filter({ has: page.getByRole('gridcell', { name: String(o.id), exact: true }) });
		await expect(row).toContainText(/3\s500\s\$/);
		await row.getByRole('gridcell').nth(3).click();
		const panel = page.getByRole('dialog', { name: new RegExp(`^№ ${o.id}(?!\\d)`) });
		const money = panel.getByRole('region', { name: 'Деньги', exact: true });
		await expect(money).toContainText(/Предоплата\s*500\s*\$/);
		await expect(money).toContainText(/К оплате\s*3\s000\s*\$/);
		await expect(panel.getByText('$', { exact: true }).first()).toBeVisible();
		// No amount shows ₽; the history keeps «…, предоплата 500 ₽» as written when the order was taken.
		await expect(panel.getByText('₽', { exact: true })).toHaveCount(0);

		await page.goto('/settings/general');
		saved = settingsSaved(page);
		await currency().fill('₽');
		await saved;
		await page.goto(`/orders?q=${encodeURIComponent(m)}&chips=all`);
		await expect(row).toContainText(/3\s500\s₽/);
	});

	// The counter only goes up and every order takes a number from it, so two browsers on one server would
	// refuse each other's numbers. Each engine therefore has a server of its own: Chromium the open one,
	// WebKit the one with the administrator.
	test('«Следующий номер заказа» gives the next order its number; a number in use is refused', async ({
		page,
		playwright
	}, testInfo) => {
		const signedIn = testInfo.project.name === 'webkit';
		const origin = signedIn ? 'http://127.0.0.1:4174' : 'http://127.0.0.1:4173';
		if (signedIn) {
			await page.goto(`${origin}/login`);
			await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
			await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
			await page.getByRole('button', { name: 'Войти' }).click();
			await expect(page).toHaveURL(/\/orders$/);
		}
		const token = signedIn ? await sessionToken(page) : null;
		const api = await playwright.request.newContext({
			baseURL: origin,
			extraHTTPHeaders: token ? { Authorization: `Bearer ${token}` } : {}
		});
		try {
			const next = async () =>
				((await (await api.get('/api/v1/orders/next-number')).json()) as { next: number }).next;
			// A jump of 10 000 shows that the setting took effect; the window of 1000 above it takes in the
			// orders other specs create on this server meanwhile.
			const wanted = (await next()) + 10_000;
			await page.goto(`${origin}/settings/general`);
			const field = page.getByRole('textbox', { name: 'Следующий номер заказа' });
			await expect(field).toHaveValue(/^\d+$/);
			await field.fill(String(wanted));
			await field.press('Enter');
			await expect
				.poll(async () => {
					const n = await next();
					return n >= wanted && n < wanted + 1000;
				})
				.toBe(true);
			const order = await createOrder(api, { clientName: uniq('Номер') });
			expect(order.id).toBeGreaterThanOrEqual(wanted);
			expect(order.id).toBeLessThan(wanted + 1000);

			// An order has that number already: the server refuses, the field is as it was.
			const shown = await field.inputValue();
			// The save of the first number may still be in flight (the page skips a second one then): again
			// until the refusal shows.
			await expect(async () => {
				await field.fill('1');
				await field.blur();
				await expect(
					page.getByText('Номер должен быть больше номеров существующих заказов')
				).toBeVisible({ timeout: 1500 });
			}).toPass();
			await expect(field).toHaveValue(shown);

			// More than the counter can hold: refused in words, nothing is sent, the field is as it was.
			await field.fill('1000000000');
			await field.blur();
			await expect(page.getByText('Слишком большой номер')).toBeVisible();
			await expect(field).toHaveValue(shown);
		} finally {
			await api.dispose();
		}
	});

	test('«О программе» показывает версию установщика', async ({ page, request }) => {
		const installer = JSON.parse(
			await readFile(new URL('../../desktop/src-tauri/tauri.conf.json', import.meta.url), 'utf8')
		) as { version: string };
		// В SemVer установщика четвёртый компонент стабильного выпуска записан как +N.
		const shownVersion = installer.version.replace(/^(\d+\.\d+\.\d+)\+(\d+)$/, '$1.$2');
		const info = (await (await request.get('/api/v1/server-info')).json()) as ServerInfo;
		const about = (await (await request.get('/api/v1/about')).json()) as AboutInfo;
		await page.goto('/settings/about');
		await expect(page.getByRole('heading', { name: 'О программе' })).toBeVisible();
		await expect(page.getByText(/В браузере.*обновляется вместе с сервером/)).toBeVisible();
		await expect(page.getByRole('button', { name: 'Проверить обновления' })).toHaveCount(0);
		expect(info.version).toBe(shownVersion);
		expect(about.version).toBe(shownVersion);
		expect(info.api_version).toBe(1);
		await expect(page.getByText(shownVersion, { exact: true })).toBeVisible();
		await expect(page.getByText(about.database, { exact: true })).toBeVisible();
		await expect(page.getByRole('button', { name: 'Скопировать' })).toBeVisible();
	});

	test('«О программе» показывает, где скачать программу, связаться с автором и поддержать проект', async ({
		page
	}) => {
		await page.goto('/settings/about');
		const main = page.getByRole('main');
		const links = [
			['Репозиторий', 'https://github.com/Scryptor/MyWork2'],
			['Скачать программу', 'https://github.com/Scryptor/MyWork2/releases'],
			['Группа ВКонтакте', 'https://vk.ru/clubremontuchet'],
			['Группа в Telegram', 'https://t.me/mywork2'],
			['Создатель ВКонтакте', 'https://vk.com/scrypto'],
			['Создатель в Telegram', 'https://t.me/scrpto89']
		] as const;
		for (const [name, url] of links) {
			const link = main.getByRole('link', { name, exact: true });
			await expect(link).toBeVisible();
			await expect(link).toHaveAttribute('href', url);
		}
		await expect(main.getByRole('heading', { name: 'Поддержать проект' })).toBeVisible();
		await expect(main.getByText('Перевод на карту', { exact: true })).toBeVisible();
		await expect(main.getByText(/^\d{4}( \d{4}){3}$/)).toBeVisible();
		await expect(main.getByText('Игорь А.', { exact: true })).toBeVisible();
	});

	test('«Заказы»: the default point offers «Не выбрана» and the live points', async ({ page }) => {
		await page.goto('/settings/orders');
		const point = page.getByRole('combobox', { name: 'Точка по умолчанию' });
		await expect(point).toBeEnabled();
		await point.click();
		await expect(page.getByRole('option', { name: 'Не выбрана' })).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(
			page.getByRole('switch', { name: 'Проверять обязательные поля при приёме' })
		).toBeEnabled();
	});
});

test.describe('signed in as the administrator', () => {
	test.use({ baseURL: 'http://127.0.0.1:4174' });

	test('the administrator may change the settings: the fields are enabled', async ({ page }) => {
		await page.goto('/login');
		await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
		await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
		await page.getByRole('button', { name: 'Войти' }).click();
		await expect(page).toHaveURL(/\/orders/);
		await page.goto('/settings/general');
		await expect(page.getByRole('textbox', { name: 'Название сервиса' })).toBeEnabled();
		await expect(page.getByText('Изменять настройки может администратор')).toHaveCount(0);
		await page.goto('/settings/orders');
		await expect(page.getByRole('textbox', { name: 'Долгая диагностика, дней' })).toBeEnabled();
	});
});

test('the section menu stays in view while a long settings page scrolls', async ({ page }) => {
	await page.goto('/settings/documents');
	await expect(page.getByRole('link', { name: 'Документы и реквизиты' })).toBeVisible();
	await page.locator('main').evaluate((el) => el.scrollTo(0, el.scrollHeight));
	await expect.poll(() => page.locator('main').evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
	await expect(page.getByRole('link', { name: 'Документы и реквизиты' })).toBeInViewport();
});

test('on a phone the section menu scrolls with the page', async ({ page }) => {
	await page.setViewportSize({ width: 375, height: 812 });
	await page.goto('/settings');
	const nav = page.getByRole('navigation', { name: 'Разделы настроек' });
	await expect(nav).toBeVisible();
	await expect(nav).not.toHaveCSS('position', 'sticky');
});

test('сочетания рабочего места меняются сразу, сохраняются и сбрасываются', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Клавиши') });
	await page.goto('/settings/shortcuts');
	const changeSearch = page.getByRole('button', {
		name: 'Изменить сочетание «Найти или выполнить»'
	});
	await changeSearch.click();
	await page.keyboard.press('Alt+Digit1');
	await expect(page.getByRole('alert')).toContainText('Неисправность');
	await page.keyboard.press('Alt+KeyK');
	const find = page.getByRole('button', { name: /^Найти или выполнить/ });
	await expect(find).toContainText('K');
	await page.reload();
	await expect(find).toContainText('K');
	await expect(find).toHaveAttribute('aria-keyshortcuts', 'Alt+K');
	await page.keyboard.press('Alt+KeyK');
	const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await expect(palette).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(palette).toBeHidden();
	await page.keyboard.press('Shift+Slash');
	const help = page.getByRole('dialog', { name: 'Клавиши' });
	await expect(help).toContainText('K');
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Вернуть стандартные сочетания' }).click();
	await expect(find).toContainText('F');
	await page.goto(`/orders/${order.id}`);
	const fault = page.getByRole('textbox', { name: 'Неисправность' });
	await expect(fault).toBeVisible();
	await page.keyboard.press('Alt+Digit1');
	await expect(fault).toBeFocused();
	await page.keyboard.press('Alt+Digit2');
	await expect(page.getByRole('textbox', { name: 'Выполненные работы' })).toBeFocused();
});
