import { expect, test } from '@playwright/test';

test.describe('fields', () => {
	test('выбор с клавиатуры, отмена и переход Tab со своим значением не вызывают ошибок в галерее', async ({
		page
	}) => {
		const errors: string[] = [];
		page.on('pageerror', (e) => errors.push(e.message));
		page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
		await page.goto('/design');
		const select = page.getByRole('combobox', { name: 'Тип устройства' });
		await expect(select).toContainText('Выберите');
		await select.click();
		await expect(page.getByRole('listbox')).toBeVisible();
		await page.keyboard.press('ArrowDown');
		await page.keyboard.press('Enter');
		await expect(page.getByRole('listbox')).toBeHidden();
		await expect(select).not.toContainText('Выберите');
		const chosen = await select.textContent();
		await select.click();
		await page.keyboard.press('ArrowDown');
		await page.keyboard.press('Escape');
		await expect(page.getByRole('listbox')).toBeHidden();
		await expect(select).toHaveText(chosen ?? '');

		const brand = page.getByRole('combobox', { name: 'Бренд' });
		await brand.fill('sam');
		await expect(page.getByRole('option', { name: /Samsung/ })).toBeVisible();
		await page.keyboard.press('Enter');
		await expect(brand).toHaveValue('Samsung');
		await brand.fill('Nokia');
		await page.keyboard.press('Tab');
		await expect(brand).not.toBeFocused();
		await expect(brand).toHaveValue('Nokia');
		expect(errors).toEqual([]);
	});

	test('segmented control arrows change the selection', async ({ page }) => {
		await page.goto('/design');
		const group = page.getByRole('radiogroup', { name: 'Срочность' });
		const first = group.getByRole('radio').first();
		await first.focus();
		await page.keyboard.press('ArrowRight');
		await expect(group.getByRole('radio').nth(1)).toBeChecked();
	});

	test('выбор дня для крайнего срока сохраняет введённое время', async ({ page }) => {
		await page.goto('/design');
		const deadline = page.getByRole('textbox', { name: 'Крайний срок', exact: true });
		const time = page.getByRole('textbox', { name: 'Время', exact: true });
		await expect(deadline).toHaveValue('05.12.2026');
		await time.fill('16:45');
		const field = page.locator('div.field').filter({ has: deadline });
		await field.getByRole('button', { name: 'Открыть календарь' }).click();
		await page
			.getByRole('grid')
			.getByRole('button', { name: /16 декабря 2026/ })
			.click();
		await expect(deadline).toHaveValue('16.12.2026');
		await expect(time).toHaveValue('16:45');
		await expect(page.getByRole('status', { name: 'Значение крайнего срока' })).toHaveText(
			'2026-12-16T16:45'
		);
	});
});

test.describe('coarse pointer', () => {
	test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

	test('tap targets are at least 44px and inputs 16px', async ({ page }) => {
		await page.goto('/design');
		await expect(page.getByRole('combobox', { name: 'Тип устройства' })).toBeVisible();
		expect(await page.evaluate(() => matchMedia('(pointer: coarse)').matches)).toBe(true);
		const height = async (loc: ReturnType<typeof page.locator>) =>
			(await loc.first().boundingBox())?.height ?? 0;
		const calendar = page.getByRole('button', { name: 'Открыть календарь' });
		const reveal = page.getByRole('button', { name: 'Показать пароль' });
		const checkbox = page.locator('label.row').filter({ hasText: 'Согласен' });
		const segment = page.getByRole('radiogroup', { name: 'Срочность' }).locator('label');
		for (const loc of [calendar, reveal, checkbox, segment]) {
			await loc.first().scrollIntoViewIfNeeded();
			expect(await height(loc)).toBeGreaterThanOrEqual(44);
		}
		await calendar.first().click();
		const popup = page.getByRole('dialog');
		await expect(popup).toBeVisible();
		const day = popup.getByRole('grid').getByRole('button').first();
		for (const loc of [
			popup.getByRole('button', { name: 'Предыдущий месяц' }),
			popup.getByRole('button', { name: 'Следующий месяц' }),
			day
		]) {
			expect(await height(loc)).toBeGreaterThanOrEqual(44);
		}
		expect((await day.boundingBox())?.width ?? 0).toBeGreaterThanOrEqual(44);
		await page.keyboard.press('Escape');
		const font = (loc: ReturnType<typeof page.locator>) =>
			loc.first().evaluate((e) => parseFloat(getComputedStyle(e).fontSize));
		expect(await font(page.getByLabel('Обычное'))).toBeGreaterThanOrEqual(16);
		expect(
			await font(page.getByRole('combobox', { name: 'Тип устройства' }))
		).toBeGreaterThanOrEqual(16);
	});
});
