import { expect, test } from '@playwright/test';
import { createOrder, uniq } from './support/api';

test('настроенный сервер отдаёт интерфейс и API с одного адреса', async ({ page, request }) => {
	const info = await request.get('/api/v1/server-info');
	expect(info.status()).toBe(200);
	expect(await info.json()).toMatchObject({ setup_required: false });
	const order = await createOrder(request, { model: uniq('M') });
	expect(order.id).toBeGreaterThan(0);
	await page.goto('/design');
	expect(new URL(page.url()).origin).toBe(new URL(info.url()).origin);
	const heading = page.getByRole('heading', { level: 1 });
	await expect(heading).toBeVisible();
	await expect(heading).toHaveText('Дизайн-система');
});

test('неизвестный адрес API даёт JSON с ошибкой 404, остальные пути открывают приложение', async ({
	request
}) => {
	const api = await request.get('/api/v1/nope');
	expect(api.status()).toBe(404);
	expect(api.headers()['content-type']).toMatch(/^application\/json\b/);
	expect(await api.json()).toMatchObject({ code: 'not_found' });
	const page = await request.get('/some/spa/route');
	expect(page.status()).toBe(200);
	expect(page.headers()['content-type']).toMatch(/^text\/html\b/);
	expect(await page.text()).toContain('<html');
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
	for (const [src, sizes] of [
		['/favicon.ico', [16, 32, 48]],
		['/mywork-192.png', [192]],
		['/mywork-512.png', [512]]
	] as const) {
		const { width, height } = await page.evaluate(async (url) => {
			const image = new Image();
			image.src = url;
			await image.decode();
			return { width: image.naturalWidth, height: image.naturalHeight };
		}, src);
		expect(sizes, src).toContain(width);
		expect(height, src).toBe(width);
	}
});
