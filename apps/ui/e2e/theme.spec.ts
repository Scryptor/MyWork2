import { expect, test } from '@playwright/test';

test('stored dark theme applies before the application starts', async ({ page }) => {
	await page.emulateMedia({ colorScheme: 'light' });
	await page.addInitScript(() => localStorage.setItem('mw.prefs', '{"theme":"dark"}'));
	// Тему задаёт скрипт в <head>. Код приложения не должен успеть исправить её за него.
	await page.route('**/*.js', (route) => route.abort());
	await page.goto('/design');
	await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
});

test('system theme follows the OS live', async ({ page }) => {
	await page.addInitScript(() => localStorage.setItem('mw.prefs', '{"theme":"system"}'));
	await page.emulateMedia({ colorScheme: 'dark' });
	await page.goto('/design');
	await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
	await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
	await page.emulateMedia({ colorScheme: 'light' });
	await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
});

test('body uses Inter Variable', async ({ page }) => {
	await page.goto('/design');
	await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
	const family = await page.evaluate(() => getComputedStyle(document.body).fontFamily);
	// Chromium serializes the family with quotes, WebKit without.
	expect(family).toMatch(/^["']?Inter Variable["']?,/);
	const loaded = await page.evaluate(async () => {
		const faces = await document.fonts.load('16px "Inter Variable"', 'Заказ');
		return faces.length;
	});
	expect(loaded).toBeGreaterThan(0);
});
