import { expect, test as base, type Page, type APIRequestContext } from '@playwright/test';
import { adminOrigin } from './support/fresh';
import {
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	sessionToken,
	createOrder,
	fetchPayments,
	uniq
} from './support/api';
import type { CashBook } from '$api/CashBook';

const test = base.extend<{ api: APIRequestContext }>({
	baseURL: async ({ browserName }, use) => use(adminOrigin('cash', browserName)),
	api: async ({ page, playwright, baseURL }, use) => {
		await login(page);
		const token = await sessionToken(page);
		const api = await playwright.request.newContext({
			baseURL,
			extraHTTPHeaders: { Authorization: `Bearer ${token}` }
		});
		try {
			await use(api);
		} finally {
			await api.dispose();
		}
	}
});
test.use({ viewport: { width: 1280, height: 800 }, screen: { width: 1280, height: 800 } });

async function login(page: Page, name = E2E_ADMIN_LOGIN, password = E2E_ADMIN_PASSWORD) {
	await page.goto('/login');
	await page.getByLabel('Логин').fill(name);
	await page.getByLabel('Пароль').fill(password);
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page).toHaveURL(/\/orders/);
}

async function makePoint(api: APIRequestContext, name: string) {
	const made = await api.post('/api/v1/service-points', { data: { name } });
	expect(made.ok(), await made.text()).toBe(true);
	return ((await made.json()) as { id: number }).id;
}

async function choose(page: Page, label: string, value: string) {
	await page.getByRole('combobox', { name: label, exact: true }).click();
	await page.getByRole('option', { name: value, exact: true }).click();
}

async function read(api: APIRequestContext, point: number) {
	const r = await api.get(`/api/v1/cash?point_id=${point}`);
	expect(r.ok(), await r.text()).toBe(true);
	return (await r.json()) as CashBook;
}

test('Сверка смены, приход со второго рабочего места, расход, возврат, выгрузка и отмена', async ({
	page,
	api
}) => {
	const point = uniq('Мастерская');
	const id = await makePoint(api, point);
	await page.reload();
	await page.getByRole('link', { name: 'Касса', exact: true }).first().click();
	await choose(page, 'Точка', point);
	await expect(page).toHaveURL(new RegExp(`p=${id}`));
	await expect(page.getByRole('button', { name: /^Период/ })).toContainText(/месяц/i);
	const dialog = page.getByRole('dialog');
	await page.getByRole('button', { name: 'Открыть смену' }).click();
	await dialog.getByRole('textbox', { name: /Наличные/ }).fill('5000');
	await dialog.getByRole('button', { name: 'Открыть смену' }).click();
	await expect(dialog).toBeHidden();
	const clientName = uniq('Тестов');
	const order = await createOrder(api, {
		clientName,
		service_point_id: id,
		payment_method: 'cash',
		prepayment: 100000
	});
	await expect(page.getByText(clientName, { exact: false }).first()).toBeVisible({
		timeout: 10000
	});
	await page.getByRole('button', { name: 'Расход', exact: true }).click();
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('200');
	await dialog.getByRole('combobox', { name: /Статья/ }).click();
	await page.getByRole('option', { name: 'Расходники' }).click();
	await dialog.getByRole('textbox', { name: /Примечание/ }).fill('Клей');
	await dialog.getByRole('button', { name: 'Записать расход' }).click();
	await expect(dialog).toBeHidden();
	await expect.poll(async () => (await read(api, id)).totals.closing).toBe(80000);
	await page.getByRole('button', { name: 'Вернуть деньги' }).click();
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('300');
	await dialog.getByRole('textbox', { name: /Причина/ }).fill('Снижение цены');
	await dialog.getByRole('button', { name: 'Вернуть деньги' }).click();
	await expect(dialog).toBeHidden();
	await expect.poll(async () => (await fetchPayments(api, order.id)).paid).toBe(70000);
	await page.getByRole('button', { name: 'Закрыть смену' }).click();
	await expect(dialog).toContainText(/5\s500/);
	await dialog.getByRole('textbox', { name: /Наличные/ }).fill('5480');
	await expect(dialog).toContainText(/−20/);
	await dialog.getByRole('button', { name: 'Закрыть смену' }).click();
	await expect(dialog).toBeHidden();
	await page.getByRole('tab', { name: 'По статьям' }).click();
	await page.getByRole('button', { name: 'Расходники', exact: true }).click();
	await expect(page.getByText('Клей', { exact: true })).toBeVisible();
	await expect(page.getByText('Снижение цены', { exact: true })).toHaveCount(0);
	const [download] = await Promise.all([
		page.waitForEvent('download'),
		page.getByRole('button', { name: /Excel/ }).click()
	]);
	expect(download.suggestedFilename()).toMatch(/Касса.*xlsx$/);
	await page.getByRole('button', { name: 'Сбросить фильтры' }).click();
	await page.getByRole('button', { name: 'Отменить возврат', exact: true }).click();
	await dialog.getByRole('textbox', { name: /Причина/ }).fill('Проверка');
	await dialog.getByRole('button', { name: 'Отменить возврат', exact: true }).click();
	await expect(dialog).toBeHidden();
	await expect.poll(async () => (await fetchPayments(api, order.id)).paid).toBe(100000);
	await page
		.getByRole('button', { name: `Заказ № ${order.id}` })
		.first()
		.click();
	await expect(page.getByRole('dialog').last()).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(page).toHaveURL(new RegExp(`p=${id}`));
});

test('Обрыв после записи не удваивает доход, телефон помещает кассу по ширине', async ({
	page,
	api
}) => {
	const id = await makePoint(api, uniq('Север'));
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto(`/cash?p=${id}`);
	await page.getByRole('button', { name: 'Приход', exact: true }).click();
	const dialog = page.getByRole('dialog');
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('1250,50');
	await dialog.getByRole('combobox', { name: /Статья/ }).click();
	await page.getByRole('option', { name: 'Продажа', exact: true }).click();
	let lose = true;
	await page.route('**/api/v1/cash', async (route) => {
		if (route.request().method() === 'POST' && lose) {
			lose = false;
			await route.fetch();
			await route.abort();
		} else await route.continue();
	});
	await dialog.getByRole('button', { name: 'Записать приход' }).click();
	await dialog.getByRole('button', { name: 'Повторить запрос' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByText('Продажа', { exact: true }).first()).toBeVisible();
	const saved = await read(api, id);
	expect(saved.total).toBe(1);
	expect(saved.totals.closing).toBe(125050);
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test('Сервер без поддержки кассы не получает новых запросов', async ({ page, api }) => {
	const model = uniq('Старый сервер');
	const service = await makePoint(api, uniq('Приёмка'));
	const order = await createOrder(api, { model, service_point_id: service });
	await page.route('**/api/v1/server-info', async (route) => {
		const response = await route.fetch();
		const body = await response.json();
		delete body.cash_ledger;
		await route.fulfill({ response, json: body });
	});
	let requests = 0;
	page.on('request', (req) => {
		if (req.url().includes('/api/v1/cash')) requests++;
	});
	await page.goto('/cash');
	await expect(page.getByText(/Обновите сервер/).first()).toBeVisible();
	await expect(page.getByRole('link', { name: 'Касса', exact: true })).toHaveCount(0);
	await page.goto('/orders?chips=all&q=' + encodeURIComponent(model));
	await page.getByRole('gridcell', { name: String(order.id), exact: true }).click();
	await page.getByRole('button', { name: 'Внести предоплату…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Предоплата по заказу № ' + order.id });
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('1200');
	await expect(dialog.getByRole('combobox', { name: 'Точка оплаты' })).toHaveCount(0);
	const [payment] = await Promise.all([
		page.waitForRequest(
			(req) =>
				req.method() === 'POST' && req.url().endsWith('/api/v1/orders/' + order.id + '/payments')
		),
		dialog.getByRole('button', { name: /^Принять/ }).click()
	]);
	await expect(dialog).toBeHidden();
	expect(payment.postDataJSON()).not.toHaveProperty('payment_point_id');
	expect((await fetchPayments(api, order.id)).paid).toBe(120000);
	expect(requests).toBe(0);
});

test('Остаток к началу дня, передача между точками и отмена не создают доход сети', async ({
	page,
	api
}) => {
	const a = uniq('Восток');
	const b = uniq('Запад');
	const src = await makePoint(api, a);
	const dst = await makePoint(api, b);
	await page.goto('/cash?p=' + src);
	const period = page.getByRole('button', { name: /^Период/ });
	const dialog = page.getByRole('dialog');
	for (const [label, code] of [
		['Неделя', 'week'],
		['Сегодня', 'today']
	]) {
		await period.press('Enter');
		await dialog.getByRole('button', { name: label, exact: true }).click();
		await dialog.getByRole('button', { name: 'Применить' }).click();
		await expect(page).toHaveURL(new RegExp('period=' + code));
	}
	await page.getByRole('button', { name: 'Начальный остаток' }).click();
	await dialog.getByRole('textbox', { name: /^Фактический остаток/ }).fill('5000');
	await dialog.getByRole('button', { name: 'Сохранить остаток' }).click();
	await expect(dialog).toBeHidden();
	await page.getByRole('button', { name: 'Перемещение', exact: true }).click();
	await dialog.getByRole('combobox', { name: /Куда/ }).click();
	await page.getByRole('option', { name: b, exact: true }).click();
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('750');
	await dialog.getByRole('button', { name: 'Переместить' }).click();
	await expect(dialog).toBeHidden();
	await expect.poll(async () => (await read(api, src)).totals.closing).toBe(425000);
	expect((await read(api, dst)).totals).toMatchObject({
		transfer: 75000,
		closing: 75000,
		income: 0,
		expense: 0
	});
	await choose(page, 'Точка', 'Все точки');
	await page.getByRole('tab', { name: 'По точкам' }).click();
	const table = page.getByRole('table', { name: 'По точкам' });
	await expect(table.getByRole('row').filter({ hasText: a })).toContainText(/5\s000.*−750.*4\s250/);
	await table.getByRole('button', { name: b, exact: true }).click();
	const journal = page.getByRole('table', { name: 'Операции кассы' });
	await expect(journal).toContainText('+750');
	await journal.getByRole('button', { name: 'Отменить операцию' }).click();
	await dialog.getByRole('textbox', { name: /Причина/ }).fill('Передача отменена');
	await dialog.getByRole('button', { name: 'Отменить операцию' }).click();
	await expect(dialog).toBeHidden();
	await expect.poll(async () => (await read(api, dst)).totals.closing).toBe(0);
	await expect(journal.getByRole('row').filter({ hasText: 'Передача отменена' })).toContainText(
		b + ' → ' + a
	);
	expect((await read(api, src)).totals).toMatchObject({
		closing: 500000,
		income: 0,
		expense: 0,
		transfer: 0
	});
	await expect(journal.getByText(/^\d{2}\.\d{2}\.\d{4}\s+\d{2}:\d{2}$/).first()).toBeVisible();
});

test('Для предоплаты можно выбрать точку отдельно от точки заказа', async ({ page, api }) => {
	const model = uniq('Планшет');
	const src = await makePoint(api, uniq('Приёмка'));
	const name = uniq('Сервис');
	const dst = await makePoint(api, name);
	const order = await createOrder(api, { model, service_point_id: src });
	await page.goto('/orders?chips=all&q=' + encodeURIComponent(model));
	await page.getByRole('gridcell', { name: String(order.id), exact: true }).click();
	await page.getByRole('button', { name: 'Внести предоплату…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Предоплата по заказу № ' + order.id });
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('925');
	await choose(page, 'Точка оплаты', name);
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	await expect(dialog).toBeHidden();
	expect((await read(api, dst)).items).toMatchObject([
		{ order_id: order.id, amount: 92500, point_id: dst }
	]);
	expect((await read(api, src)).total).toBe(0);
});

test('Сотрудник с одним правом просмотра видит журнал без команд записи и выгрузки', async ({
	browser,
	baseURL,
	api
}) => {
	const role = await api.post('/api/v1/roles', {
		data: { name: uniq('Наблюдатель'), permissions: ['cash_view'] }
	});
	expect(role.ok(), await role.text()).toBe(true);
	const user = uniq('observer');
	const password = 'e2e-cash-readonly';
	const clerk = await api.post('/api/v1/users', {
		data: {
			login: user,
			display_name: 'Наблюдатель',
			role_id: (await role.json()).id,
			password,
			can_sign_in: true,
			is_master: false
		}
	});
	expect(clerk.ok(), await clerk.text()).toBe(true);
	const id = await makePoint(api, uniq('Точка'));
	const clientName = uniq('Клиент');
	await createOrder(api, {
		clientName,
		service_point_id: id,
		payment_method: 'card',
		prepayment: 50000
	});
	const viewer = await browser.newPage({ baseURL, viewport: { width: 1280, height: 800 } });
	try {
		await login(viewer, user, password);
		await viewer.goto('/cash?p=' + id);
		await expect(viewer.getByText(clientName, { exact: true })).toBeVisible();
		await expect(
			viewer.getByRole('button', {
				name: /^(Приход|Расход|Перемещение|В Excel|Открыть смену|Вернуть деньги|Начальный остаток)$/
			})
		).toHaveCount(0);
		await expect(viewer.getByRole('link', { name: 'Отчёты', exact: true })).toHaveCount(0);
	} finally {
		await viewer.close();
	}
});
