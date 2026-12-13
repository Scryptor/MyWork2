import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import type { LoginResponse } from '$api/LoginResponse';
import type { Role } from '$api/Role';
import type { User } from '$api/User';
import {
	createOrder,
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	fetchOrder,
	masterId,
	sessionToken,
	uniq
} from './support/api';

// The master of an order is a user marked «Мастер» (plan 5.8): the card, the filter, a disabled master.
// The server of 4173 runs in open mode (every permission). Each test makes its own masters and orders.

const gridOf = (page: Page) => page.getByRole('grid', { name: 'Заказы' });
const rowOf = (page: Page, id: number) =>
	gridOf(page)
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });
const panelOf = (page: Page, id: number) =>
	page.getByRole('dialog', { name: new RegExp(`^№ ${id}(?!\\d)`) });

async function openPanel(page: Page, marker: string, id: number) {
	await page.goto(`/orders?q=${encodeURIComponent(marker)}&chips=all`);
	await rowOf(page, id).getByRole('gridcell').nth(3).click();
	await expect(panelOf(page, id)).toBeVisible();
	await expect(panelOf(page, id).getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
}

/** The master is disabled: a user who left; his old orders keep him. */
async function disable(request: APIRequestContext, id: number) {
	const users = (await (await request.get('/api/v1/users')).json()) as User[];
	const user = users.find((u) => u.id === id)!;
	const r = await request.patch(`/api/v1/users/${id}`, {
		params: { version: user.version },
		data: { active: false }
	});
	expect(r.ok()).toBe(true);
}

test('the master is changed in the card from the list of masters', async ({ page, request }) => {
	const m = uniq('M');
	const first = uniq('Мастер');
	const second = uniq('Мастер');
	await masterId(request, first);
	await masterId(request, second);
	const o = await createOrder(request, { model: m, master: first });
	await openPanel(page, m, o.id);
	const field = panelOf(page, o.id).getByRole('combobox', { name: 'Мастер' });
	await expect(field).toContainText(first);
	await field.click();
	await page.getByRole('option', { name: second, exact: true }).click();
	await expect.poll(async () => (await fetchOrder(request, o.id)).master).toBe(second);
});

test('a disabled master stays in his order with a mark and is not offered', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const gone = uniq('Уволен');
	const other = uniq('Мастер');
	const goneId = await masterId(request, gone);
	await masterId(request, other);
	const o = await createOrder(request, { model: m, master: gone });
	await disable(request, goneId);
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	const field = panel.getByRole('combobox', { name: 'Мастер' });
	await expect(panel.getByText('отключён', { exact: true })).toBeVisible();
	await expect(field).toHaveText(gone);
	await expect(field.getByTitle(`${gone} (отключён)`)).toBeVisible();
	await field.click();
	await expect(page.getByRole('option', { name: other, exact: true })).toBeVisible();
	await page.getByRole('option', { name: `${gone} (отключён)` }).click({ force: true });
	await expect.poll(async () => (await fetchOrder(request, o.id)).master).toBe(gone);
});

test('the filter «Мастер» picks the orders of one master user', async ({ page, request }) => {
	const m = uniq('M');
	const mine = uniq('Мастер');
	const theirs = uniq('Мастер');
	await masterId(request, mine);
	await masterId(request, theirs);
	const a = await createOrder(request, { model: m, master: mine });
	const b = await createOrder(request, { model: m, master: theirs });
	await page.goto(`/orders?q=${encodeURIComponent(m)}&chips=all`);
	await expect(rowOf(page, a.id)).toBeVisible();
	await expect(rowOf(page, b.id)).toBeVisible();

	await page.getByRole('button', { name: /^Фильтры/ }).click();
	const menu = page.getByRole('dialog', { name: 'Фильтры' });
	await menu.getByRole('combobox', { name: 'Мастер' }).click();
	await page.getByRole('option', { name: mine, exact: true }).click();
	await menu.getByRole('button', { name: 'Применить' }).click();
	await expect(rowOf(page, a.id)).toBeVisible();
	await expect(rowOf(page, b.id)).toHaveCount(0);
	await expect(page.getByText(`Мастер: ${mine}`, { exact: true })).toBeVisible();
	await expect(page).toHaveURL(/master_id=\d+/);

	await page.getByRole('button', { name: `Убрать «Мастер: ${mine}»` }).click();
	await expect(rowOf(page, b.id)).toBeVisible();
});

test('a saved address with the master as text still filters', async ({ page, request }) => {
	const m = uniq('M');
	const mine = uniq('Мастер');
	const theirs = uniq('Мастер');
	await masterId(request, mine);
	await masterId(request, theirs);
	const a = await createOrder(request, { model: m, master: mine });
	const b = await createOrder(request, { model: m, master: theirs });
	await page.goto(
		`/orders?q=${encodeURIComponent(m)}&chips=all&master=${encodeURIComponent(mine)}`
	);
	await expect(rowOf(page, a.id)).toBeVisible();
	await expect(rowOf(page, b.id)).toHaveCount(0);
	await expect(page.getByText(`Мастер: ${mine}`, { exact: true })).toBeVisible();
});

test.describe('Назначение мастера с проверкой прав', () => {
	test.use({ baseURL: 'http://127.0.0.1:4174' });

	test('мастер берёт свободный заказ только себе, приёмщик может сменить мастера', async ({
		page,
		request,
		playwright,
		baseURL
	}) => {
		const password = E2E_ADMIN_PASSWORD;
		async function headers(login: string) {
			const response = await request.post('/api/v1/auth/login', {
				data: { login, password, device_label: 'Назначение мастера' }
			});
			await expect(response).toBeOK();
			const { token }: LoginResponse = await response.json();
			return { Authorization: `Bearer ${token}` };
		}
		const admin = await playwright.request.newContext({
			baseURL,
			extraHTTPHeaders: await headers(E2E_ADMIN_LOGIN)
		});
		try {
			const roles: Role[] = await (await admin.get('/api/v1/roles')).json();
			const roleResult = await admin.post('/api/v1/roles', {
				data: { name: uniq('Исполнитель'), permissions: ['orders_create', 'orders_edit'] }
			});
			await expect(roleResult).toBeOK();
			const role: Role = await roleResult.json();
			async function employee(role_id: number, is_master: boolean): Promise<User> {
				const login = uniq('employee');
				const display_name = uniq(is_master ? 'Мастер' : 'Приёмщик');
				const response = await admin.post('/api/v1/users', {
					data: { login, display_name, password, role_id, is_master, can_sign_in: true }
				});
				await expect(response).toBeOK();
				return response.json();
			}
			const master = await employee(role.id, true);
			const receiver = await employee(roles.find((r) => r.name === 'Приёмщик')!.id, false);
			const otherName = uniq('Мастер');
			const other = await masterId(admin, otherName);
			const order = await createOrder(admin, { model: uniq('Модель') });

			await page.goto('/login');
			await page.getByLabel('Логин').fill(master.login);
			await page.getByLabel('Пароль').fill(password);
			await page.getByRole('button', { name: 'Войти' }).click();
			await expect(gridOf(page)).toBeVisible();
			const mine = { Authorization: `Bearer ${await sessionToken(page)}` };
			const choices = page.getByRole('listbox').getByRole('option');
			// Черновик был сохранён до снятия права назначения.
			await page.evaluate(
				(masterId) => localStorage.setItem('mw.intake.draft', JSON.stringify({ masterId })),
				other
			);
			await page.keyboard.press('n');
			const intake = page.getByRole('dialog', { name: 'Новый заказ' });
			const intakeMaster = intake.getByRole('combobox', { name: 'Мастер' });
			await expect(intakeMaster).toContainText('Не выбран');
			await intakeMaster.click();
			await expect(choices).toHaveText(['Не выбран', master.display_name]);
			await page.keyboard.press('Escape');
			await intake.getByRole('button', { name: 'Отмена' }).click();

			await openPanel(page, order.model, order.id);
			const field = panelOf(page, order.id).getByRole('combobox', { name: 'Мастер' });
			await field.click();
			await expect(choices).toHaveText(['Не выбран', master.display_name]);
			await page.getByRole('option', { name: master.display_name, exact: true }).click();
			const current = () => fetchOrder(admin, order.id);
			await expect.poll(async () => (await current()).master_user_id).toBe(master.id);
			await expect(field).toContainText(master.display_name);
			await expect(field).toBeDisabled();

			async function assign(headers: Record<string, string>, master_user_id: number | null) {
				const { version } = await current();
				return request.patch(`/api/v1/orders/${order.id}?version=${version}`, {
					headers,
					data: { master_user_id }
				});
			}
			expect((await assign(mine, null)).status()).toBe(403);
			expect((await assign(mine, other)).status()).toBe(403);
			const reception = await headers(receiver.login);
			await expect(await assign(reception, other)).toBeOK();
			await openPanel(page, order.model, order.id);
			await expect(field).toContainText(otherName);
			await expect(field).toBeDisabled();
			expect((await assign(mine, master.id)).status()).toBe(403);
			expect((await current()).master_user_id).toBe(other);
		} finally {
			await admin.dispose();
		}
	});
});
