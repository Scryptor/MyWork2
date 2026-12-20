import { expect, test } from '@playwright/test';

test('the design system page opens', async ({ page }) => {
	await page.goto('/design');
	await expect(page.getByRole('heading', { level: 1 })).toHaveText('Дизайн-система');
});

test('браузер открывает значки вкладки и домашнего экрана', async ({ page }) => {
	await page.goto('/orders');
	const tab = page.locator('link[rel="icon"]');
	const home = page.locator('link[rel="apple-touch-icon"]');
	// При запуске SvelteKit заменяет относительные адреса значков на абсолютные.
	const icon = new URL('/mywork-192.png', page.url()).href;
	await expect(tab).toHaveJSProperty('href', icon);
	await expect(home).toHaveJSProperty('href', icon);

	// Для отсутствующего файла сервер может вернуть HTML со статусом 200.
	for (const src of ['/favicon.ico', '/mywork-192.png', '/mywork-512.png']) {
		const width = await page.evaluate(async (url) => {
			const image = new Image();
			image.src = url;
			await image.decode();
			return image.naturalWidth;
		}, src);
		expect(width, src).toBeGreaterThan(0);
	}
});
