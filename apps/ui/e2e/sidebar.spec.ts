import { parseDate } from '@internationalized/date';
import { expect, test, type Locator, type Page } from '@playwright/test';
import type { ServerInfo } from '$api/ServerInfo';
import { createOrder, uniq } from './support/api';
import { ownOrigin } from './support/fresh';

const wide = { width: 1440, height: 900 };
test.use({
	screen: wide,
	viewport: wide,
	// Проверяем также обычную полосу прокрутки, которая занимает место в меню.
	launchOptions: async ({ browserName }, use) =>
		use(
			browserName === 'chromium'
				? {
						ignoreDefaultArgs: ['--hide-scrollbars'],
						args: ['--disable-features=OverlayScrollbar,FluentOverlayScrollbar']
					}
				: {}
		)
});

const sidebar = (page: Page) => page.getByRole('navigation', { name: 'Разделы', exact: true });
const pin = (page: Page) => sidebar(page).getByRole('button', { name: 'Закрепить панель' });
const unpin = (page: Page) => sidebar(page).getByRole('button', { name: 'Открепить панель' });
const leave = (page: Page) => page.mouse.move(800, 350);

test('меню ссылок боковой панели отключено только в программе для компьютера', async ({ page }) => {
	await page.goto('/orders');
	const nav = sidebar(page);
	const icon = nav.getByRole('link', { name: 'Клиенты' }).locator('svg');
	await expect(icon).toBeVisible();
	const menuAllowed = (locator: Locator) =>
		locator.evaluate((node) =>
			node.dispatchEvent(
				new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 })
			)
		);
	expect(await menuAllowed(icon)).toBe(true);
	await page.evaluate(() => {
		Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });
	});
	try {
		expect(await menuAllowed(icon)).toBe(false);
		expect(await menuAllowed(unpin(page))).toBe(true);
	} finally {
		await page.evaluate(() => Reflect.deleteProperty(window, '__TAURI_INTERNALS__'));
	}
	await icon.click();
	await expect(page).toHaveURL(/\/clients$/);
});

async function checkMark(link: Locator) {
	const glyph = (await link.locator('svg').boundingBox())!;
	const dot = (await link.locator('span[aria-hidden="true"]').boundingBox())!;
	expect(dot.x).toBeGreaterThanOrEqual(glyph.x + glyph.width);
	expect(dot.x + dot.width).toBeLessThanOrEqual(48);
}

test('закрепление меняет ширину списка, наведение сохраняет положение списка и значков', async ({
	page,
	request
}) => {
	await createOrder(request, { model: uniq('Звонок'), need_call: true });
	await page.goto('/orders');
	const nav = sidebar(page);
	const call = nav.getByRole('link', { name: /Позвонить/ });
	await expect(call).toBeVisible();
	const settings = nav.getByRole('link', { name: 'Настройки' });
	const mainX = () => page.getByRole('main').evaluate((el) => el.getBoundingClientRect().left);
	await expect(unpin(page)).toBeVisible();
	const button = (await unpin(page).boundingBox())!;
	const link = (await settings.boundingBox())!;
	expect(button.x).toBeGreaterThanOrEqual(link.x + link.width);
	expect(button.y + button.height / 2).toBeCloseTo(link.y + link.height / 2, 0);
	const fullX = await mainX();
	expect(fullX).toBe(208);
	await unpin(page).click();
	await expect(page).toHaveURL(/\/orders$/);
	await leave(page);
	await expect(nav).toHaveCSS('width', '48px');
	expect(await nav.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	await checkMark(call);
	await expect.poll(mainX).toBe(48);
	const collapsedX = await mainX();
	const clients = nav.getByRole('link', { name: 'Клиенты' });
	const icon = clients.locator('svg');
	const before = await icon.boundingBox();
	await icon.hover();
	await expect(nav).toHaveCSS('width', '208px');
	await expect(clients.getByText('Клиенты')).toBeVisible();
	expect(await icon.boundingBox()).toEqual(before);
	expect(await mainX()).toBe(collapsedX);
	await pin(page).click();
	await leave(page);
	await expect.poll(mainX).toBe(fullX);
	await expect(nav).toHaveCSS('width', '208px');
	await expect(unpin(page)).toBeVisible();
	await settings.click();
	await expect(page).toHaveURL(/\/settings/);
});

test('при длинном списке видов булавка остаётся внизу, последний вид доступен', async ({
	page,
	request
}) => {
	await createOrder(request, { model: uniq('Длинное меню'), need_call: true });
	await page.addInitScript(() => {
		const views = Array.from({ length: 20 }, (_, i) => ({
			name: `Вид ${i + 1}`,
			search: `q=${i}`
		}));
		localStorage.setItem('mw.views', JSON.stringify(views));
	});
	await page.setViewportSize({ width: 1440, height: 520 });
	await page.goto('/orders');
	const nav = sidebar(page);
	const last = nav.getByRole('link', { name: 'Вид 20', exact: true });
	await expect(last).toBeAttached();
	await expect(unpin(page)).toBeInViewport({ ratio: 1 });
	const edge = await nav.evaluate((el) => ({
		bottom: el.getBoundingClientRect().bottom,
		padding: parseFloat(getComputedStyle(el).paddingTop)
	}));
	const button = (await unpin(page).boundingBox())!;
	expect(edge.bottom - button.y - button.height).toBeCloseTo(edge.padding, 0);
	await unpin(page).click();
	await leave(page);
	await expect(nav).toHaveCSS('width', '48px');
	await checkMark(nav.getByRole('link', { name: /Позвонить/ }));
	await nav.hover();
	await expect(pin(page)).toBeInViewport({ ratio: 1 });
	await last.scrollIntoViewIfNeeded();
	await last.click();
	await expect(page).toHaveURL(/q=19/);
	await expect(pin(page)).toBeInViewport({ ratio: 1 });
});

test('выбор сохраняется после перезагрузки и не меняет узкое меню и телефон', async ({ page }) => {
	await page.goto('/orders');
	await expect(unpin(page)).toBeVisible();
	await unpin(page).click();
	await leave(page);
	await page.reload();
	const nav = sidebar(page);
	await expect(nav).toHaveCSS('width', '48px');
	await page.setViewportSize({ width: 1000, height: 720 });
	await expect(nav.getByText('Заказы')).toHaveCount(0);
	await nav.hover();
	await expect(nav).toHaveCSS('width', '48px');
	await expect(pin(page)).toHaveCount(0);
	await page.setViewportSize({ width: 390, height: 740 });
	await expect(nav).toHaveCount(0);
	await expect(page.getByRole('navigation', { name: 'Основная навигация' })).toBeVisible();
	await leave(page);
	await page.setViewportSize(wide);
	await expect(nav).toHaveCSS('width', '48px');
	await nav.hover();
	await pin(page).click();
	await leave(page);
	await page.reload();
	await expect(unpin(page)).toBeVisible();
	await expect(nav).toHaveCSS('width', '208px');
});

test('клавиатура раскрывает меню, справка не закрывается при уходе мыши', async ({ page }) => {
	await page.goto('/orders');
	const nav = sidebar(page);
	await expect(unpin(page)).toBeVisible();
	await unpin(page).click();
	await leave(page);
	await expect(nav).toHaveCSS('width', '48px');
	await nav.hover();
	const help = nav.getByRole('button', { name: 'Что такое «Требуют внимания»' });
	await help.click();
	await leave(page);
	const dialog = page.getByRole('dialog', { name: 'Требуют внимания' });
	await expect(dialog).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(help).toBeFocused();
	await expect(nav).toHaveCSS('width', '208px');
	await nav.getByRole('link', { name: 'Настройки' }).focus();
	await page.keyboard.press('Tab');
	await expect(pin(page)).toBeFocused();
	await page.keyboard.press('Shift+Tab');
	// В WebKit для Mac обратный Tab может пропустить ссылки и перейти сразу к справке.
	expect(await nav.evaluate((el) => el.contains(document.activeElement))).toBe(true);
	await expect(pin(page)).not.toBeFocused();
	await page.keyboard.press('Tab');
	await expect(pin(page)).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(unpin(page)).toBeFocused();
	await page.getByRole('searchbox', { name: 'Фильтр списка' }).focus();
	await expect(nav).toHaveCSS('width', '208px');
});

test('отказ локального хранилища не блокирует открепление и навигацию', async ({ page }) => {
	await page.addInitScript(() => {
		Object.defineProperty(window, 'localStorage', {
			get() {
				throw new DOMException('Storage unavailable', 'SecurityError');
			}
		});
	});
	await page.goto('/orders');
	await expect(unpin(page)).toBeVisible();
	await unpin(page).click();
	await leave(page);
	const nav = sidebar(page);
	await expect(nav).toHaveCSS('width', '48px');
	await nav.getByRole('link', { name: 'Клиенты' }).click();
	await expect(page).toHaveURL(/\/clients/);
	await leave(page);
	await expect(nav).toHaveCSS('width', '48px');
});

test.describe('сенсорный экран', () => {
	test.use({ hasTouch: true, reducedMotion: 'reduce' });

	test('панель можно закрепить снова без наведения', async ({ page }) => {
		await page.goto('/orders');
		await expect(unpin(page)).toBeVisible();
		await unpin(page).tap();
		await expect(sidebar(page)).toHaveCSS('width', '48px');
		await pin(page).tap();
		await expect(page).toHaveURL(/\/orders$/);
		await expect(sidebar(page)).toHaveCSS('width', '208px');
		await expect(unpin(page)).toBeVisible();
	});
});

test.describe('срок диагностики', () => {
	test.use({
		baseURL: async ({ browserName }, use) => use(ownOrigin('sidebar', browserName))
	});

	test('подпись и счётчик следуют за настройкой, ссылка отбирает только просроченные заказы', async ({
		page,
		request,
		browser,
		baseURL
	}) => {
		const info: ServerInfo = await (await request.get('/api/v1/server-info')).json();
		const today = parseDate(info.server_time.slice(0, 10));
		const marker = uniq('Проверка');
		for (const days of [5, 8, 400]) {
			await createOrder(request, {
				model: `${marker}-${days}`,
				received_at: `${today.subtract({ days })}T00:00:00`
			});
		}
		await page.goto('/settings/orders');
		const nav = sidebar(page);
		const link = nav.getByRole('link', { name: /диагн/i });
		await expect(link).toContainText('Диагн. > 4 дн.');
		await expect(link.getByText('3', { exact: true })).toBeVisible();
		// Вторая станция уже открыта. Новые настройки придут без перезагрузки приложения.
		const station = await browser.newPage({ baseURL, screen: wide, viewport: wide });
		try {
			await station.goto('/clients');
			const otherNav = sidebar(station);
			const otherLink = otherNav.getByRole('link', { name: /диагн/i });
			await expect(otherLink).toContainText('Диагн. > 4 дн.');
			const field = page.getByRole('textbox', { name: 'Долгая диагностика, дней' });
			for (const [days, count] of [
				['7', '2'],
				['365', '1']
			] as const) {
				await field.fill(days);
				await field.blur();
				await expect(link.getByText(`Диагн. > ${days} дн.`)).toBeVisible();
				await expect(link.getByText(count, { exact: true })).toBeVisible();
				if (days === '7') await otherNav.getByRole('link', { name: /^Заказы/ }).click();
				else await otherLink.click();
				await expect(otherLink.getByText(count, { exact: true })).toBeVisible();
				await expect(otherLink).toContainText(`Диагн. > ${days} дн.`);
			}
			await expect(station).toHaveURL(/attention=longDiagnostics/);
		} finally {
			await station.close();
		}
		await link.click();
		await expect(page).toHaveURL(/attention=longDiagnostics/);
		await expect(link).toHaveAttribute('aria-current', 'page');
		const label = link.getByText('Диагн. > 365 дн.');
		await page.evaluate(() => document.fonts.ready.then(() => undefined));
		expect(await label.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
		const rows = page
			.getByRole('grid', { name: 'Заказы' })
			.getByRole('row')
			.filter({ hasText: marker });
		await expect(rows).toHaveCount(1);
		await expect(rows).toContainText(`${marker}-400`);
	});
});
