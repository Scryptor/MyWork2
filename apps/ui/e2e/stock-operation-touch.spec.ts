import { expect, test } from '@playwright/test';
import { uniq } from './support/api';

test.use({ viewport: { width: 320, height: 680 }, hasTouch: true, isMobile: true });

test('Списание на узком экране с увеличенным текстом сохраняет видимые количество и цену', async ({
	page,
	request
}) => {
	const name = uniq('Экран');
	const added = await request.post('/api/v1/stock', {
		data: { name, quantity: 32, price: 150000 }
	});
	await expect(added).toBeOK();
	const item = await added.json();
	await page.addInitScript(() =>
		localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
	);
	await page.goto('/stock?item=' + item.id);
	const stock = page.getByRole('region', { name: 'Остатки и хранение' });
	for (const label of [/Уменьшить остаток/, /Изменить остаток/, /Увеличить остаток/]) {
		const control = stock.getByRole('button', { name: label });
		const box = await control.boundingBox();
		expect(box?.height).toBeGreaterThanOrEqual(44);
		expect(box?.width).toBeGreaterThanOrEqual(44);
	}
	await stock.getByRole('button', { name: /Уменьшить остаток/ }).tap();
	const form = page.getByRole('dialog', { name: 'Списание', exact: true });
	const quantity = form.getByRole('textbox', { name: 'Количество' });
	await expect(quantity).toBeAttached();
	expect(await quantity.evaluate((el) => el.clientWidth)).toBeGreaterThan(0);
	await quantity.fill('12');
	await form.getByRole('textbox', { name: 'Цена за штуку' }).focus();
	for (const field of [quantity, form.getByRole('textbox', { name: 'Цена за штуку' })]) {
		await expect(field).toBeVisible();
		expect(
			await field.evaluate((el) => el.clientWidth >= el.scrollWidth && el.clientWidth > 0)
		).toBe(true);
	}
	await expect(form).toContainText(/Потери\s*18\s000\s₽/);
	await form.getByRole('button', { name: 'Списать', exact: true }).tap();
	await expect(form).toBeHidden();
	await expect(stock).toContainText('Всего 20 шт.');
});
