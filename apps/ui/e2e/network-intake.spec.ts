import { expect, test, type APIRequest, type APIRequestContext, type Page } from '@playwright/test';
import type { LoginResponse } from '$api/LoginResponse';
import type { OrderPage } from '$api/OrderPage';
import type { StockItem } from '$api/StockItem';
import type { Role } from '$api/Role';
import {
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	uniq,
	uniqPhone,
	createOrder,
	patchOrder,
	issueOnCredit,
	createClient,
	warrantyIntake
} from './support/api';

const origin = 'http://127.0.0.1:4174';
test.use({ baseURL: origin });

async function signIn(page: Page, login: string) {
	await page.goto('/login');
	await page.getByLabel('Логин').fill(login);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page).toHaveURL(/\/orders/);
}

test('мастер видит принятый на другом рабочем месте заказ в открытом списке', async ({
	page,
	browser,
	request
}) => {
	const admin = await request.post('/api/v1/auth/login', {
		data: { login: E2E_ADMIN_LOGIN, password: E2E_ADMIN_PASSWORD, device_label: 'Тест' }
	});
	await expect(admin).toBeOK();
	const { token }: LoginResponse = await admin.json();
	const headers = { Authorization: `Bearer ${token}` };
	const roles: Role[] = await (await request.get('/api/v1/roles', { headers })).json();
	const receiver = uniq('receiver');
	const technician = uniq('master');
	for (const [login, role] of [
		[receiver, 'Приёмщик'],
		[technician, 'Мастер']
	] as const) {
		const response = await request.post('/api/v1/users', {
			headers,
			data: {
				login,
				display_name: login,
				password: E2E_ADMIN_PASSWORD,
				role_id: roles.find((r) => r.name === role)!.id,
				can_sign_in: true,
				is_master: role === 'Мастер'
			}
		});
		await expect(response).toBeOK();
	}

	await signIn(page, receiver);
	const workplace = await browser.newContext({ baseURL: origin });
	try {
		const master = await workplace.newPage();
		await signIn(master, technician);
		const model = uniq('Модель');
		const filter = master.getByRole('searchbox', { name: 'Фильтр списка' });
		await filter.fill(model);
		await expect(master.getByText('Ничего не нашлось')).toBeVisible();
		// Новая загрузка документа уничтожила бы этот объект вместе со страницей.
		const documentBefore = await master.evaluateHandle(() => document);
		await page.keyboard.press('n');
		const intake = page.getByRole('dialog', { name: 'Новый заказ' });
		await intake.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
		await intake.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Тестов'));
		await intake.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
		await intake.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
		await intake.getByRole('combobox', { name: /^Модель/ }).fill(model);
		await intake.getByRole('textbox', { name: /^Неисправность/ }).fill('Не заряжается');
		await intake.getByRole('button', { name: /^Принять/ }).click();
		await expect(intake).toBeHidden();
		const row = master.getByRole('row').filter({ hasText: model });
		await expect(row).toBeVisible();
		const result = await request.get('/api/v1/orders', { headers, params: { query: model } });
		await expect(result).toBeOK();
		const orders: OrderPage = await result.json();
		const order = orders.items.find((o) => o.model === model)!;
		const updatedModel = model + '-2';
		await expect(
			await request.patch(`/api/v1/orders/${order.id}?version=${order.version}`, {
				headers,
				data: { model: updatedModel }
			})
		).toBeOK();
		await expect(row).toContainText(updatedModel);
		await expect(filter).toHaveValue(model);
		expect(await master.evaluate((before) => before === document, documentBefore)).toBe(true);
	} finally {
		await workplace.close();
	}
});

test('список склада показывает изменение остатка с другого рабочего места', async ({
	page,
	request
}) => {
	await signIn(page, E2E_ADMIN_LOGIN);
	await page.goto('/stock');
	const name = uniq('Плата');
	const auth = await request.post('/api/v1/auth/login', {
		data: { login: E2E_ADMIN_LOGIN, password: E2E_ADMIN_PASSWORD, device_label: 'Второе место' }
	});
	await expect(auth).toBeOK();
	const { token }: LoginResponse = await auth.json();
	const headers = { Authorization: `Bearer ${token}` };
	const filter = page.getByRole('searchbox', { name: 'Фильтр списка' });
	await filter.fill(name);
	await expect(page).toHaveURL(/q=/);
	const created = await request.post('/api/v1/stock', {
		headers,
		data: {
			name,
			device_type: '',
			part_type: '',
			brand: '',
			model: '',
			color: '',
			note: '',
			quantity: 12,
			price: 10000,
			restock_threshold: 0
		}
	});
	await expect(created).toBeOK();
	const item: StockItem = await created.json();
	const row = page.getByRole('row').filter({ hasText: name });
	await expect(row.getByRole('gridcell', { name: '12', exact: true })).toBeVisible();
	const result = await request.patch(`/api/v1/stock/${item.id}?version=${item.version}`, {
		headers,
		data: { quantity: 11 }
	});
	await expect(result).toBeOK();
	await expect(row.getByRole('gridcell', { name: '11', exact: true })).toBeVisible();
	await expect(filter).toHaveValue(name);
});

async function otherWorkplace(request: APIRequestContext, factory: APIRequest) {
	const login = await request.post('/api/v1/auth/login', {
		data: { login: E2E_ADMIN_LOGIN, password: E2E_ADMIN_PASSWORD, device_label: 'Приёмщик' }
	});
	await expect(login).toBeOK();
	const { token }: LoginResponse = await login.json();
	return factory.newContext({
		baseURL: origin,
		extraHTTPHeaders: { Authorization: `Bearer ${token}` }
	});
}

test('Открытая карточка видит связанную гарантию и убирает жалобу после смены клиента на другом компьютере', async ({
	page,
	request,
	playwright
}) => {
	const other = await otherWorkplace(request, playwright.request);
	try {
		const parent = await createOrder(other, { model: uniq('Замена'), master: uniq('Сотрудник') });
		const first = await issueOnCredit(
			other,
			await patchOrder(other, parent.id, { work_done: 'Дисплей', final_price: 500000 })
		);
		const client = await createClient(other);
		await signIn(page, E2E_ADMIN_LOGIN);
		await page.goto(`/orders/${parent.id}`);
		const history = page.getByRole('region', { name: 'Гарантийные случаи', exact: true });
		await expect(history).toContainText('Гарантийных случаев не было');
		const message = uniq('Обращение клиента');
		const child = await warrantyIntake(other, first.id, message);
		await expect(history).toContainText(message);
		const decision = await other.post(
			`/api/v1/orders/${child.id}/warranty-decision?version=${child.version}`,
			{ data: { state: 'covered', conclusion: 'Брак дисплея' } }
		);
		await expect(decision).toBeOK();
		await expect(history).toContainText('Гарантия подтверждена');
		await patchOrder(other, child.id, { client_id: client.id });
		await expect(history).toContainText('Гарантийных случаев не было');
		await expect(history).not.toContainText(message);
		await expect(history.getByRole('link', { name: `№ ${child.id}` })).toHaveCount(0);
	} finally {
		await other.dispose();
	}
});

test('комментарий с другого рабочего места появляется в карточке и сохраняет черновик', async ({
	page,
	request,
	playwright
}) => {
	const other = await otherWorkplace(request, playwright.request);
	try {
		const order = await createOrder(other, { model: uniq('Комментарий') });
		await signIn(page, E2E_ADMIN_LOGIN);
		await page.goto('/orders/' + order.id);
		const feed = page
			.getByRole('main')
			.getByRole('region', { name: 'Комментарии мастеров', exact: true });
		await expect(feed.getByText('Записей пока нет')).toBeVisible();
		const field = feed.getByRole('textbox', { name: 'Новая запись' });
		await field.fill('Мой черновик');
		const body = uniq('Плата готова');
		const response = await other.post(`/api/v1/orders/${order.id}/comments`, {
			data: { body, request_key: uniq() }
		});
		expect(response.ok(), await response.text()).toBe(true);
		await expect(feed.getByRole('listitem')).toContainText(body);
		await expect(field).toHaveValue('Мой черновик');
	} finally {
		await other.dispose();
	}
});
