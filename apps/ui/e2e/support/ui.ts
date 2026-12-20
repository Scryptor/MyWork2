import { expect, type Locator, type Page } from '@playwright/test';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD } from './api';

export async function signIn(page: Page, login: string, password: string): Promise<void> {
	await page.goto('/login');
	await page.getByLabel('Логин').fill(login);
	await page.getByLabel('Пароль').fill(password);
	await page.getByRole('button', { name: 'Войти' }).click();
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
