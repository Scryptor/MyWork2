import { expect, test } from '@playwright/test';

test('стили галереи используют цвета статусов, толщину иконок и системную настройку движения', async ({
	page
}) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/design');
	await test.step('заливка и текст статуса берутся из палитры', async () => {
		const badge = page.locator('#basics .badge.st-violet').first();
		const { actual, expected, tokens } = await badge.evaluate((el) => {
			const probe = document.createElement('div');
			const root = getComputedStyle(document.documentElement);
			probe.style.backgroundColor = root.getPropertyValue('--st-violet-bg');
			probe.style.color = root.getPropertyValue('--st-violet-fg');
			const tokens = [probe.style.backgroundColor, probe.style.color];
			document.body.append(probe);
			const p = getComputedStyle(probe);
			const e = { bg: p.backgroundColor, fg: p.color };
			probe.remove();
			const c = getComputedStyle(el);
			return { actual: { bg: c.backgroundColor, fg: c.color }, expected: e, tokens };
		});
		expect(tokens).not.toContain('');
		expect(expected.fg).not.toBe(expected.bg);
		expect(actual).toEqual(expected);
	});
	await test.step('у иконок Lucide толщина линии 1,75', async () => {
		const icon = page.locator('#basics svg.lucide').first();
		await expect(icon).toBeAttached();
		const widths = await icon.evaluate((svg) =>
			[svg, ...svg.querySelectorAll('*')].map((el) => parseFloat(getComputedStyle(el).strokeWidth))
		);
		expect([...new Set(widths)]).toEqual([1.75]);
	});
	await test.step('индикатор загрузки реагирует на настройку движения', async () => {
		const ring = page.locator('#basics .spinner .ring').first();
		await expect(ring).toBeAttached();
		const animation = () => ring.evaluate((el) => getComputedStyle(el).animationName);
		expect(await animation()).toBe('none');
		await page.emulateMedia({ reducedMotion: 'no-preference' });
		expect(await animation()).not.toBe('none');
	});
});

test('an icon button opens its tooltip on keyboard focus', async ({ page }) => {
	await page.goto('/design');
	const button = page.locator('#basics').getByRole('button', { name: 'Найти' });
	await button.scrollIntoViewIfNeeded();
	await page.locator('#basics').getByRole('button', { name: 'ghost lg' }).focus();
	for (let i = 0; i < 40 && !(await button.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(button).toBeFocused();
	await expect(page.getByRole('tooltip')).toHaveText('Найти');
});

test('a flag icon tooltip opens on hover and on keyboard focus', async ({ page }) => {
	await page.goto('/design');
	const flag = page.locator('#basics .flag').first();
	await flag.scrollIntoViewIfNeeded();
	await flag.hover();
	await expect(page.getByRole('tooltip', { name: 'Позвонить' })).toBeVisible();
	await page.mouse.move(0, 0);
	await expect(page.getByRole('tooltip')).toHaveCount(0);
	await page.locator('#basics').getByRole('button', { name: 'Добавить' }).focus();
	for (let i = 0; i < 40 && !(await flag.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(flag).toBeFocused();
	await expect(page.getByRole('tooltip', { name: 'Позвонить' })).toBeVisible();
});
