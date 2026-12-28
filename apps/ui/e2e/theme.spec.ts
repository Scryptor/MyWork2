import { expect, test } from '@playwright/test';

test('цвет рамки при приёме применяется в тёмной теме, отключается и сбрасывается отдельно', async ({
	page
}) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/settings/appearance');
	await page.getByRole('radio', { name: 'Тёмная' }).check();
	await page.getByRole('radio', { name: 'Компактная' }).check();
	const group = page.getByRole('radiogroup', { name: 'Рамка обязательных полей при приёме' });
	const preview = page.getByText('Пример пустого поля', { exact: true });
	await expect(group.getByRole('radio', { name: 'Янтарная' })).toBeChecked();
	const amber = await preview.evaluate((el) => getComputedStyle(el).borderTopColor);
	await group.getByRole('radio', { name: 'Синяя' }).check();
	await expect(preview).not.toHaveCSS('border-top-color', amber);
	await page.reload();
	await expect(group.getByRole('radio', { name: 'Синяя' })).toBeChecked();
	const blue = await preview.evaluate((el) => getComputedStyle(el).borderTopColor);
	const intake = async () => {
		await page.goto('/orders');
		await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
		await page.keyboard.press('n');
		const sheet = page.getByRole('dialog', { name: 'Новый заказ' });
		const box = (name: RegExp) =>
			sheet.locator('.mw-box').filter({
				has: page.getByRole('combobox', { name })
			});
		const optional = box(/^Откуда узнали$/);
		const normal = await optional.evaluate((el) => getComputedStyle(el).borderTopColor);
		return { name: box(/^ФИО$/), normal };
	};
	const active = await intake();
	await expect(active.name).toHaveCSS('border-top-color', blue);
	expect(blue).not.toBe(active.normal);
	await page.goto('/settings/appearance');
	await group.getByRole('radio', { name: 'Без подсветки' }).check();
	await expect(preview).toHaveCSS('border-top-color', active.normal);
	const off = await intake();
	await expect(off.name).toHaveCSS('border-top-color', off.normal);
	await off.name.hover();
	await expect(off.name).not.toHaveCSS('border-top-color', off.normal);
	await off.name.getByRole('combobox').focus();
	await expect(off.name).toHaveCSS('outline-style', 'solid');
	await page.goto('/settings/appearance');
	await page.getByRole('button', { name: 'Сбросить цвет' }).click();
	await expect(preview).toHaveCSS('border-top-color', amber);
	await expect(page.getByRole('radio', { name: 'Тёмная' })).toBeChecked();
	await expect(page.getByRole('radio', { name: 'Компактная' })).toBeChecked();
});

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
