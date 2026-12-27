import { expect, test } from '@playwright/test';

// «Что это?»: the icon next to a label opens a small window; Esc returns focus to the icon, and while the
// window is open the one-key hotkeys do nothing.

test.use({ screen: { width: 1280, height: 720 }, viewport: { width: 1280, height: 720 } });

test('подсказка блокирует N до закрытия, Esc возвращает фокус на значок', async ({ page }) => {
	await page.clock.install();
	await page.goto('/settings/orders');
	const icon = page.getByRole('button', { name: 'Что такое «Долгая диагностика, дней»' });
	await expect(icon).toBeVisible();
	await icon.click();
	const dialog = page.getByRole('dialog', { name: 'Долгая диагностика, дней' });
	await expect(dialog).toBeVisible();
	await expect(dialog).toContainText('Диагностика');
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	await page.keyboard.press('n');
	// Одиночная клавиша срабатывает после паузы сканера в 35 мс.
	await page.clock.fastForward(100);
	await expect(dialog).toBeVisible();
	await expect(intake).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(icon).toBeFocused();
	// The icon is outside the label: the field did not get the focus.
	await expect(page.getByRole('textbox', { name: 'Долгая диагностика, дней' })).not.toBeFocused();
	await page.keyboard.press('n');
	await expect(intake).toBeVisible();
});

test('«Понятно» closes the hint', async ({ page }) => {
	await page.goto('/settings/orders');
	await page.getByRole('button', { name: 'Что такое «Давно готов, дней»' }).click();
	const dialog = page.getByRole('dialog', { name: 'Давно готов, дней' });
	await expect(dialog).toBeVisible();
	await dialog.getByRole('button', { name: 'Понятно' }).click();
	await expect(dialog).toBeHidden();
});

test('the sidebar «Требуют внимания» explains its four rules', async ({ page }) => {
	await page.goto('/orders');
	const icon = page.getByRole('button', { name: 'Что такое «Требуют внимания»' });
	await icon.click();
	const dialog = page.getByRole('dialog', { name: 'Требуют внимания' });
	for (const rule of ['Позвонить', 'Заказать запчасть', 'Долгая диагностика', 'Давно готовы']) {
		await expect(dialog).toContainText(rule);
	}
	await page.keyboard.press('Escape');
	await expect(icon).toBeFocused();
});
