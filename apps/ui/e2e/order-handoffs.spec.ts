import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import type { LoginResponse } from '$api/LoginResponse';
import type { Order } from '$api/Order';
import type { Role } from '$api/Role';
import type { User } from '$api/User';
import {
	createOrder,
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	fetchOrder,
	issueOnCredit,
	warrantyIntake,
	patchOrder,
	sessionToken,
	statusId,
	uniq,
	uniqPhone
} from './support/api';

test.use({ viewport: { width: 1280, height: 720 }, screen: { width: 1280, height: 720 } });

const reportUrl = (type: string) =>
	'/reports?tab=handoffs&period=all&t=' + encodeURIComponent(type);
const team = (page: Page) => page.getByRole('table', { name: 'Сотрудники' });
const actions = (page: Page) => page.getByRole('list', { name: 'Операции' });

async function prepare(api: APIRequestContext, order: Order) {
	return patchOrder(api, order.id, { work_done: 'Чистка', final_price: 10_000 });
}

test('без входа шесть операций ведут к трём заказам и обратно на ту же страницу', async ({
	request,
	page
}) => {
	const type = uniq('Планшет');
	const master = uniq('Мастер');
	const ready = await statusId(request, 'Готов');
	const ids: number[] = [];
	for (let i = 0; i < 3; i++) {
		const order = await createOrder(request, {
			device_type: type,
			model: type,
			master,
			status_id: ready
		});
		await issueOnCredit(request, await prepare(request, order));
		ids.push(order.id);
	}

	await page.goto('/reports?period=all');
	await page.getByRole('tab', { name: 'Приём и выдача' }).click();
	const device = page.getByRole('combobox', { name: 'Тип устройства' });
	await device.fill(type);
	await device.press('Enter');
	await expect(page).toHaveURL(/t=/);
	await expect(
		team(page)
			.getByRole('row', { name: /Без входа/ })
			.getByRole('cell')
	).toHaveText(['3', '3']);
	await expect(page.getByRole('button', { name: 'В Excel' })).toHaveCount(0);
	await expect(actions(page).getByRole('button')).toHaveCount(5);
	await page.getByRole('button', { name: 'Следующая страница' }).click();
	const range = page.getByText('6–6 из 6');
	await expect(range).toBeVisible();
	const last = actions(page).getByRole('button', { name: new RegExp(`Приём.*№ ${ids[0]}\\b`) });
	await last.click();
	const panel = page.getByRole('dialog', { name: /^№/ });
	await expect(panel).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
	await expect(last).toBeFocused();
	await page.reload();
	await expect(range).toBeVisible();
	const back = page.url();
	await page
		.getByRole('region', { name: 'Операции сотрудника' })
		.getByRole('link', { name: 'Заказы', exact: true })
		.click();
	const grid = page.getByRole('grid', { name: 'Заказы' });
	for (const id of ids)
		await expect(grid.getByRole('gridcell', { name: String(id), exact: true })).toBeVisible();
	await expect(grid.getByRole('row').filter({ hasText: type })).toHaveCount(3);
	await page.getByRole('link', { name: /К отчёту/ }).click();
	await expect(page).toHaveURL(back);
	await expect(range).toBeVisible();
	await page.getByRole('radio', { name: 'Выдача 3' }).check();
	await expect(actions(page).getByRole('button', { name: /Выдача/ })).toHaveCount(3);
	await expect(range).toBeHidden();
	await page.goBack();
	await expect(range).toBeVisible();
});

test('без входа отчёт замечает отмену после закрытия панели и новый приём', async ({
	page,
	request
}) => {
	const type = uniq('Плеер');
	const order = await createOrder(request, {
		device_type: type,
		master: uniq('Мастер'),
		status_id: await statusId(request, 'Готов')
	});
	await prepare(request, order);
	await page.goto(reportUrl(type));
	await actions(page).getByRole('button', { name: /Приём/ }).click();
	const panel = page.getByRole('dialog', { name: /^№/ });
	await panel.getByRole('button', { name: /^Выдать/ }).click();
	const dialog = page.getByRole('dialog', { name: `Выдача заказа № ${order.id}` });
	await dialog.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
	await expect(dialog).toBeHidden();
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
	const total = team(page).getByRole('row', { name: /Итого/ }).getByRole('cell');
	await expect(total).toHaveText(['1', '1']);
	await page
		.getByRole('status', { name: 'Уведомления' })
		.getByRole('button', { name: 'Отменить' })
		.click();
	await expect(total).toHaveText(['1', '0']);
	await expect(actions(page).getByRole('button')).toHaveCount(1);

	await page.keyboard.press('n');
	const sheet = page.getByRole('dialog', { name: 'Новый заказ' });
	await sheet.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	await sheet.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Тестов'));
	await sheet.getByRole('combobox', { name: /^Тип устройства/ }).fill(type);
	await sheet.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
	await sheet.getByRole('combobox', { name: /^Модель/ }).fill(uniq('Модель'));
	await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Нет звука');
	await sheet.getByRole('button', { name: /^Принять/ }).click();
	await expect(sheet).toBeHidden();
	await expect(total).toHaveText(['2', '0']);
	await expect(actions(page).getByRole('button')).toHaveCount(2);
});

test('на телефоне гарантийное обращение входит в приём, операции идут под сотрудниками', async ({
	request,
	page
}) => {
	await page.setViewportSize({ width: 360, height: 800 });
	const type = uniq('Телефон');
	const order = await createOrder(request, {
		device_type: type,
		master: uniq('Мастер'),
		status_id: await statusId(request, 'Готов')
	});
	const issued = await issueOnCredit(request, await prepare(request, order));
	const child = await warrantyIntake(request, issued.id, 'Не заряжается');
	expect(child.id).not.toBe(order.id);
	await page.goto(reportUrl(type));
	await page.getByRole('radio', { name: 'Приём 2' }).check();
	await expect(actions(page).getByRole('button')).toHaveCount(2);
	await expect(actions(page).getByRole('button', { name: /Приём по гарантии/ })).toBeVisible();
	const table = (await team(page).boundingBox())!;
	const list = (await actions(page).boundingBox())!;
	expect(list.y).toBeGreaterThanOrEqual(table.y + table.height);
	for (const rect of [table, list]) {
		expect(rect.x).toBeGreaterThanOrEqual(0);
		expect(rect.x + rect.width).toBeLessThanOrEqual(360);
	}
});

const origin = 'http://127.0.0.1:4174';
async function signIn(page: Page, login: string) {
	await page.goto('/login');
	await page.getByLabel('Логин').fill(login);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page).toHaveURL(/\/orders/);
}

test.describe('Рабочие места с входом', () => {
	test.use({ baseURL: origin });
	test('приёмщик, выдача администратором и мастером без кассы, отмена массовой выдачи', async ({
		page,
		browser,
		playwright,
		request
	}) => {
		await signIn(page, E2E_ADMIN_LOGIN);
		const session = (token: string) =>
			playwright.request.newContext({
				baseURL: origin,
				extraHTTPHeaders: { Authorization: `Bearer ${token}` }
			});
		const admin = await session((await sessionToken(page))!);
		const other = await browser.newContext({ baseURL: origin });
		try {
			const roles: Role[] = await (await admin.get('/api/v1/roles')).json();
			const roleResult = await admin.post('/api/v1/roles', {
				data: { name: uniq('Без кассы'), permissions: ['orders_edit', 'clients_view'] }
			});
			await expect(roleResult).toBeOK();
			const role: Role = await roleResult.json();
			async function employee(login: string, role_id: number, is_master: boolean): Promise<User> {
				const response = await admin.post('/api/v1/users', {
					data: {
						login,
						display_name: login,
						password: E2E_ADMIN_PASSWORD,
						role_id,
						can_sign_in: true,
						is_master
					}
				});
				await expect(response).toBeOK();
				return response.json();
			}
			const receiver = await employee(
				uniq('receiver'),
				roles.find((r) => r.name === 'Приёмщик')!.id,
				false
			);
			const master = await employee(uniq('master'), role.id, true);
			const auth = await request.post('/api/v1/auth/login', {
				data: { login: receiver.login, password: E2E_ADMIN_PASSWORD, device_label: 'Приём' }
			});
			await expect(auth).toBeOK();
			const { token }: LoginResponse = await auth.json();
			const intake = await session(token);
			const type = uniq('Часы');
			const model = uniq('Партия');
			const ready = await statusId(admin, 'Готов');
			await page.goto(reportUrl(type));
			await expect(page.getByText('За этот период приёмов и выдач нет')).toBeVisible();
			const before = await page.evaluateHandle(() => document);
			const counts = (name: string) =>
				team(page)
					.getByRole('row', { name: new RegExp(name) })
					.getByRole('cell');
			const batch: Order[] = [];
			try {
				for (const name of [uniq('Заказ'), model, model]) {
					const order = await createOrder(intake, {
						device_type: type,
						model: name,
						master_user_id: master.id,
						status_id: ready
					});
					const filled = await prepare(admin, order);
					if (name === model) batch.push(filled);
					else await issueOnCredit(admin, filled);
				}
			} finally {
				await intake.dispose();
			}
			await expect(counts(receiver.display_name)).toHaveText(['3', '0']);
			await expect(counts('Администратор')).toHaveText(['0', '1']);
			await expect(actions(page).getByRole('button')).toHaveCount(3);
			const technician = await other.newPage();
			await signIn(technician, master.login);
			await technician.goto('/reports?tab=handoffs');
			await expect(
				technician.getByText('Отчёты может смотреть пользователь с правом «Отчёты»')
			).toBeVisible();
			await technician.goto('/orders?chips=all&q=' + encodeURIComponent(model));
			const grid = technician.getByRole('grid', { name: 'Заказы' });
			for (const { id } of batch)
				await expect(grid.getByRole('gridcell', { name: String(id), exact: true })).toBeVisible();
			await grid.getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
			const selection = technician.getByRole('region', { name: 'Выбранные строки' });
			await expect(selection).toBeVisible();
			await expect(selection.getByRole('button', { name: 'Мастер' })).toHaveCount(0);
			await selection.getByRole('button', { name: 'Статус' }).click();
			await technician.getByRole('menuitem', { name: 'Выдан' }).click();
			const dialog = technician.getByRole('dialog', { name: 'Дата выдачи' });
			await expect(dialog.getByRole('textbox', { name: /Оплата/ })).toHaveCount(0);
			await expect(dialog.getByRole('button', { name: 'Не ставить' })).toBeDisabled();
			for (const { id } of batch)
				await dialog
					.getByRole('group', { name: `Заказ № ${id}`, exact: true })
					.getByRole('checkbox', { name: /Оставить в долг 100\s₽/ })
					.check();
			await dialog.getByRole('button', { name: 'Не ставить' }).click();
			const toasts = technician.getByRole('status', { name: 'Уведомления' });
			await expect(toasts).toContainText('Статус «Выдан» у 2 заказов');
			for (const { id } of batch)
				expect(await fetchOrder(admin, id)).toMatchObject({
					issued_at: null,
					issued_by: { user_id: master.id }
				});
			await toasts.getByRole('button', { name: 'Отменить' }).click();
			for (const { id } of batch)
				await expect.poll(async () => (await fetchOrder(admin, id)).status_id).toBe(ready);

			const id = batch[0]!.id;
			await grid.getByRole('gridcell', { name: String(id), exact: true }).click();
			const panel = technician.getByRole('dialog', { name: /^№/ });
			await expect(panel).toContainText(receiver.display_name);
			await panel.getByRole('button', { name: /^Выдать/ }).click();
			const issueDialog = technician.getByRole('dialog', { name: `Выдача заказа № ${id}` });
			await expect(issueDialog).toContainText(`Выдаёт ${master.display_name}`);
			await expect(issueDialog.getByRole('textbox', { name: 'Платит сейчас' })).toHaveCount(0);
			await expect(issueDialog.getByRole('button', { name: 'Уступить остаток…' })).toHaveCount(0);
			await issueDialog.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
			const debt = technician.getByRole('alertdialog', { name: 'Выдать заказ в долг?' });
			await expect(debt).toContainText('Долг клиента 100 ₽');
			await expect(debt.getByRole('button', { name: 'Вернуться к заказу' })).toBeVisible();
			await debt.getByRole('button', { name: 'Выдать в долг' }).click();
			await expect(issueDialog).toBeHidden();
			expect((await fetchOrder(admin, id)).settlement?.kind).toBe('collectible');

			await expect(counts(receiver.display_name)).toHaveText(['3', '0']);
			await expect(counts('Администратор')).toHaveText(['0', '1']);
			await expect(counts(master.display_name)).toHaveText(['0', '1']);
			await expect(counts('Итого')).toHaveText(['3', '2']);
			expect(await page.evaluate((original) => original === document, before)).toBe(true);
		} finally {
			await other.close();
			await admin.dispose();
		}
	});
});
