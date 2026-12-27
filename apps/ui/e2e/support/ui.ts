import { expect, type Locator, type Page } from '@playwright/test';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD } from './api';

// У только что открытой формы WebKit может вернуть фокус на логин уже во время
// ввода пароля. Ждём автофокус и проверяем оба поля до отправки.
export async function submitLogin(
	page: Page,
	{
		login = E2E_ADMIN_LOGIN,
		password = E2E_ADMIN_PASSWORD,
		remember
	}: { login?: string; password?: string; remember?: boolean } = {}
): Promise<void> {
	const name = page.getByLabel('Логин', { exact: true });
	const secret = page.getByLabel('Пароль', { exact: true });
	await expect(name).toBeFocused();
	await name.fill(login);
	await secret.fill(password);
	await expect(name).toHaveValue(login);
	await expect(secret).toHaveValue(password);
	if (remember !== undefined)
		await page.getByLabel('Запомнить на этом устройстве').setChecked(remember);
	await page.getByRole('button', { name: 'Войти', exact: true }).click();
}

export async function signIn(page: Page, login: string, password: string): Promise<void> {
	await page.goto('/login');
	await submitLogin(page, { login, password });
	await expect(page).toHaveURL(/\/orders/);
}

export function signInAdmin(page: Page): Promise<void> {
	return signIn(page, E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD);
}

/** Клавиша Mod определяется по платформе страницы, включая эмуляцию телефона. */
export function mod(page: Page): Promise<'Meta' | 'Control'> {
	return page.evaluate(() => (/Mac|iPhone|iPad/.test(navigator.platform) ? 'Meta' : 'Control'));
}

/** Панель заказа № 1 не должна совпадать с панелью заказа № 10. */
export function orderPanel(page: Page, id: number): Locator {
	return page.getByRole('dialog', { name: new RegExp(`^№ ${id}(?!\\d)`) });
}

/** Прямой адрес заказа через палитру команд, с переходом назад на исходный экран. */
export async function openOrderLink(page: Page, id: number) {
	await expect(page.getByRole('grid', { name: 'Заказы' })).toBeVisible();
	const modifier = await mod(page);
	await page.keyboard.press(modifier + '+KeyF');
	const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await palette.getByRole('combobox').fill(String(id));
	await expect(palette.getByRole('option').first()).toContainText('№ ' + id);
	await page.keyboard.press(modifier + '+Enter');
	await expect(page).toHaveURL(new RegExp('/orders/' + id + '$'));
}
