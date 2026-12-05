import { expect, test as base, type Page } from '@playwright/test';
import type { ServerInfo } from '$api/ServerInfo';
import type { Role } from '$api/Role';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD, sessionToken, uniq } from './support/api';
import { adminOrigin } from './support/fresh';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(adminOrigin('assignments', browserName))
});

async function signIn(page: Page, login: string) {
	await page.goto('/login');
	await page.getByLabel('Логин').fill(login);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page).toHaveURL(/\/orders/);
}

test('two employees share one checklist across desktop and phone', async ({
	page,
	browser,
	baseURL
}) => {
	await signIn(page, E2E_ADMIN_LOGIN);
	const nav = page.getByRole('navigation', { name: 'Разделы' });
	const board = nav.getByRole('link', { name: 'Поручения' });
	await expect(board).toBeVisible();

	const headers = { Authorization: `Bearer ${await sessionToken(page)}` };
	const roles: Role[] = await (await page.request.get('/api/v1/roles', { headers })).json();
	const technician = roles.find((role) => role.name === 'Мастер')!;
	const names = [uniq('Анна'), uniq('Илья')];
	const logins = [uniq('anna'), uniq('ilya')];
	for (const [i, name] of names.entries()) {
		const response = await page.request.post('/api/v1/users', {
			headers,
			data: {
				display_name: name,
				login: logins[i],
				password: E2E_ADMIN_PASSWORD,
				role_id: technician.id,
				can_sign_in: true,
				is_master: true
			}
		});
		await expect(response).toBeOK();
	}

	await board.click();
	await expect(page.getByRole('radio', { name: 'Мне', exact: true })).toBeChecked();
	await page.getByRole('button', { name: 'Дать поручение' }).click();
	const form = page.getByRole('dialog');
	const title = uniq('Передать возвраты курьеру');
	await form.getByRole('textbox', { name: 'Название' }).fill(title);
	for (const name of names) await form.getByRole('checkbox', { name, exact: true }).check();
	await form.getByRole('textbox', { name: 'Шаги' }).fill('Собрать коробки\nПередать курьеру');
	await form.getByRole('checkbox', { name: 'Срочно', exact: true }).check();
	await form.getByRole('button', { name: 'Дать поручение' }).click();
	await expect(form).toBeHidden();

	const phone = await browser.newContext({ baseURL, viewport: { width: 390, height: 844 } });
	try {
		const employee = await phone.newPage();
		await signIn(employee, logins[0]!);
		await employee.getByRole('button', { name: 'Ещё', exact: true }).click();
		await employee
			.getByRole('dialog', { name: 'Ещё' })
			.getByRole('link', { name: 'Поручения' })
			.click();
		await employee.getByRole('button', { name: title, exact: true }).click();
		await employee.getByRole('checkbox', { name: 'Собрать коробки' }).check();
		await expect(employee.getByText('1 из 2', { exact: true })).toBeVisible();
		expect(
			await employee.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)
		).toBe(true);
	} finally {
		await phone.close();
	}

	const colleague = await browser.newContext({ baseURL });
	try {
		const employee = await colleague.newPage();
		await signIn(employee, logins[1]!);
		await employee.goto('/assignments');
		await employee.getByRole('button', { name: title, exact: true }).click();
		await expect(employee.getByRole('checkbox', { name: 'Собрать коробки' })).toBeChecked();
		await employee.getByRole('checkbox', { name: 'Передать курьеру' }).check();
		await expect(
			employee
				.getByRole('region', { name: 'Карточка поручения' })
				.getByText('2 из 2', { exact: true })
		).toBeVisible();
	} finally {
		await colleague.close();
	}
	await page.goto('/assignments');
	await page.getByRole('radio', { name: 'Я поручил' }).click();
	await page.getByRole('button', { name: title, exact: true }).click();
	await expect(
		page.getByRole('region', { name: 'Карточка поручения' }).getByText('2 из 2', { exact: true })
	).toBeVisible();
});

test('a pinned notice and a whole-shift assignment are visible together', async ({ page }) => {
	await signIn(page, E2E_ADMIN_LOGIN);
	await page.goto('/assignments');
	const title = uniq('Сдать кассу');
	const notice = uniq('Курьер приедет после обеда');
	await page.getByRole('button', { name: 'Закрепить объявление' }).click();
	const form = page.getByRole('dialog');
	await form.getByRole('textbox', { name: 'Текст объявления' }).fill(notice);
	await form.getByRole('button', { name: 'Сохранить' }).click();
	await expect(form).toBeHidden();
	await page.getByRole('button', { name: 'Дать поручение' }).click();
	await form.getByRole('textbox', { name: 'Название' }).fill(title);
	await form.getByRole('checkbox', { name: 'Вся смена' }).check();
	await form.getByRole('button', { name: 'Дать поручение' }).click();
	await expect(form).toBeHidden();
	await page.goto('/assignments');
	await expect(page.getByText(notice, { exact: true })).toBeVisible();
	await page.getByRole('button', { name: title, exact: true }).click();
	const saved = page.waitForResponse(
		(r) => r.request().method() === 'PUT' && r.url().endsWith('/completion')
	);
	await page.getByRole('checkbox', { name: 'Выполнено', exact: true }).check();
	expect((await saved).ok()).toBe(true);
	await page.reload();
	await expect(page.getByRole('checkbox', { name: 'Выполнено', exact: true })).toBeChecked();
});

test('deadline filters compose with urgency and survive a reload', async ({ page }) => {
	await signIn(page, E2E_ADMIN_LOGIN);
	const headers = { Authorization: `Bearer ${await sessionToken(page)}` };
	const info: ServerInfo = await (await page.request.get('/api/v1/server-info')).json();
	const day = info.server_time.slice(0, 10);
	const late = uniq('Заказать термобумагу');
	const due = uniq('Подготовить возвраты');
	const normal = uniq('Проверить накладную');
	for (const [title, due_at, urgent] of [
		[late, '2000-01-01T10:00:00', true],
		[due, day + 'T23:59:59', true],
		[normal, day + 'T23:59:59', false]
	] as const) {
		await expect(
			await page.request.post('/api/v1/assignments', {
				headers,
				data: { title, due_at, urgent, whole_team: true }
			})
		).toBeOK();
	}
	await page.goto('/assignments');
	const row = (title: string) => page.getByRole('button', { name: title, exact: true });
	await page.getByRole('radio', { name: 'На сегодня', exact: true }).click();
	await expect(row(normal)).toBeVisible();
	await expect(row(late)).toHaveCount(0);
	await page.getByRole('checkbox', { name: 'Срочные', exact: true }).check();
	await expect(row(normal)).toHaveCount(0);
	await page.reload();
	await expect(row(due)).toBeVisible();
	await expect(page.getByRole('checkbox', { name: 'Срочные', exact: true })).toBeChecked();
	await page.getByRole('radio', { name: 'Просроченные', exact: true }).click();
	await expect(row(late)).toBeVisible();
	await expect(row(due)).toHaveCount(0);
});
