import { expect, test as base, type Page, type APIRequestContext } from '@playwright/test';
import { adminOrigin } from './support/fresh';
import { sessionToken, createOrder, fetchPayments, uniq } from './support/api';
import type { CashBook } from '$api/CashBook';
import { signIn, signInAdmin } from './support/ui';

const test = base.extend<{ api: APIRequestContext }>({
	baseURL: async ({ browserName }, use) => use(adminOrigin('cash', browserName)),
	api: async ({ page, playwright, baseURL }, use) => {
		await signInAdmin(page);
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

test('клавиатура открывает остаток пустого месяца, переход к заказу не меняет кассу', async ({
	page,
	api
}) => {
	const name = uniq('Платежи');
	const id = await makePoint(api, name);
	const other = uniq('Другая точка');
	await makePoint(api, other);
	const order = await createOrder(api, {
		received_at: '2020-06-02T10:00:00',
		service_point_id: id,
		prepayment: 12345
	});
	await page.routeWebSocket('**/api/v1/orders/events*', () => {});
	await page.route('**/api/v1/cash/opening?*', (route) => route.abort(), { times: 1 });
	await page.goto(`/cash?p=${id}&period=custom&from=2020-07-01&to=2020-07-31`);
	await expect(page.getByText('Нет операций за выбранный период')).toBeVisible();
	const toggle = page.getByRole('button', { name: /^На начало/ });
	await expect(toggle).toHaveAccessibleName(/123,45/);
	await toggle.press('Enter');
	const details = page.getByRole('region', { name: /^Из чего сложился остаток/ });
	await details.getByRole('button', { name: 'Повторить' }).click();
	await expect(details).toContainText('02.06.2020');
	await expect(details).toContainText(name);
	await expect(details).toContainText(/«Не указан».*способ оплаты/);
	await expect(details).toContainText('+123,45');
	await details.getByRole('button', { name: `Заказ № ${order.id}` }).click();
	await expect(page.getByRole('dialog').last()).toBeVisible();
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Начальный остаток' }).click();
	await expect(page.getByRole('dialog', { name: 'Начальный остаток' })).toBeVisible();
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Фильтры' }).click();
	await choose(page, 'Способ оплаты', 'Карта');
	await expect(page).toHaveURL(/method=card/);
	await expect(details).toContainText('+123,45');
	await page.setViewportSize({ width: 360, height: 740 });
	await expect(details.getByRole('button', { name: `Заказ № ${order.id}` })).toBeVisible();
	expect(await details.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
	await choose(page, 'Точка', other);
	await expect(toggle).toHaveAttribute('aria-expanded', 'false');
	await expect(details).toBeHidden();
	await toggle.press('Space');
	await expect(details).toContainText('Нет операций, повлиявших на остаток');
	expect((await read(api, id)).total).toBe(1);
});

test('на прежнем сервере работает сводка без запроса расшифровки', async ({ page }) => {
	await signInAdmin(page);
	await page.route('**/api/v1/server-info', async (route) => {
		const response = await route.fetch();
		const body = await response.json();
		delete body.cash_opening;
		await route.fulfill({ response, json: body });
	});
	await page.goto('/cash');
	await expect(page.getByText('На начало', { exact: true })).toBeVisible();
	await expect(page.getByRole('button', { name: /^На начало/ })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Начальный остаток' })).toBeVisible();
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
		await signIn(viewer, user, password);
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

for (const mode of ['пустой ответ', 'обрыв и отказ при повторе'] as const) {
	test(`Подтверждение расхода · ${mode}`, async ({ page, api }) => {
		const id = await makePoint(api, uniq('Сверка'));
		await page.goto(`/cash?p=${id}`);
		await page.getByRole('button', { name: 'Расход', exact: true }).click();
		const dialog = page.getByRole('dialog');
		const amount = dialog.getByRole('textbox', { name: /^Сумма/ });
		await amount.fill('99,55');
		await dialog.getByRole('combobox', { name: /Статья/ }).click();
		await page.getByRole('option', { name: 'Расходники' }).click();
		const sent: string[] = [];
		await page.route('**/api/v1/cash', async (route) => {
			if (route.request().method() !== 'POST') return route.continue();
			sent.push(route.request().postData()!);
			if (sent.length === 1) {
				const response = await route.fetch();
				expect(response.ok()).toBe(true);
				if (mode === 'пустой ответ') return route.fulfill({ status: 200, body: '' });
				return route.abort();
			}
			if (sent.length === 2) {
				return mode === 'пустой ответ'
					? route.fulfill({ status: 200, json: { id: 0 } })
					: route.fulfill({
							status: 429,
							json: { code: 'rate_limited', message: 'Повторите позже' }
						});
			}
			return route.continue();
		});
		await dialog.getByRole('button', { name: 'Записать расход' }).click();
		const retry = dialog.getByRole('button', { name: 'Повторить запрос' });
		await expect(retry).toBeVisible();
		await expect(amount).toBeDisabled();
		await Promise.all([
			page.waitForResponse((r) => r.request().method() === 'POST' && r.url().endsWith('/cash')),
			retry.click()
		]);
		await expect(retry).toBeEnabled();
		await expect(amount).toBeDisabled();
		await retry.click();
		await expect(dialog).toBeHidden();
		expect(sent).toHaveLength(3);
		expect(new Set(sent).size).toBe(1);
		const book = await read(api, id);
		expect(book.total).toBe(1);
		expect(book.totals.closing).toBe(-9955);
	});
}

test('Сверка аванса без способа не удваивает наличные', async ({ page, api }) => {
	const id = await makePoint(api, uniq('Перенос'));
	const order = await createOrder(api, {
		received_at: '2020-06-02T10:00:00',
		prepayment: 50000,
		service_point_id: id
	});
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/cash?p=' + id);
	const dialog = page.getByRole('dialog');
	const start = page.getByRole('button', { name: 'Начальный остаток' });
	await start.click();
	await expect(dialog).toContainText(/без способа оплаты/i);
	await dialog.getByRole('combobox', { name: 'Способ оплаты' }).click();
	await page.getByRole('option', { name: 'Не указан', exact: true }).click();
	await dialog.getByRole('textbox', { name: /^Фактический остаток/ }).fill('0');
	await dialog.getByRole('button', { name: 'Сохранить остаток' }).click();
	await expect(dialog).toBeHidden();
	await start.click();
	await dialog.getByRole('textbox', { name: /^Фактический остаток/ }).fill('500');
	await dialog.getByRole('button', { name: 'Сохранить остаток' }).click();
	await expect(dialog).toBeHidden();
	const book = await read(api, id);
	expect(book.totals.closing).toBe(50000);
	expect(book.by_method.find((row) => row.key === 'unknown')?.totals.closing).toBe(0);
	expect(book.by_method.find((row) => row.key === 'cash')?.totals.closing).toBe(50000);
	expect((await fetchPayments(api, order.id)).paid).toBe(50000);
});

test('Архивная точка заказа требует выбрать точку оплаты', async ({ page, api }) => {
	const src = await makePoint(api, uniq('Закрыта'));
	const model = uniq('Модель');
	const order = await createOrder(api, { model, service_point_id: src });
	const archive = await api.patch('/api/v1/service-points/' + src, { data: { archived: true } });
	expect(archive.ok(), await archive.text()).toBe(true);
	await page.goto('/orders?chips=all&q=' + encodeURIComponent(model));
	await page.getByRole('gridcell', { name: String(order.id), exact: true }).click();
	await page.getByRole('button', { name: 'Внести предоплату…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Предоплата по заказу № ' + order.id });
	await expect(dialog).toContainText(/в архиве/i);
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('520');
	await choose(page, 'Точка оплаты', 'Без точки');
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	await expect(dialog).toBeHidden();
	expect((await read(api, src)).total).toBe(0);
	expect(
		(await read(api, 0)).items.some((row) => row.order_id === order.id && row.amount === 52000)
	).toBe(true);
});

test('Объединение статей сохраняет историю кассы и не запрашивает замену в заказах', async ({
	page,
	api
}) => {
	const point = await makePoint(api, uniq('Склад'));
	const first = uniq('Поставка');
	const second = uniq('Запчасти');
	await page.goto('/settings/dictionaries?kind=cash_expense');
	const field = page.getByRole('textbox', { name: 'Добавить значение' });
	for (const name of [first, second]) {
		await field.fill(name);
		await field.press('Enter');
		await expect(page.getByRole('button', { name, exact: true })).toBeVisible();
	}
	const day = (await (await api.get('/api/v1/server-info')).json()).server_time.slice(0, 10);
	const expense = await api.post('/api/v1/cash', {
		data: {
			request_key: uniq(),
			operation: {
				kind: 'expense',
				point_id: point,
				day,
				amount: 1500,
				method: 'cash',
				category: first,
				contact: '',
				note: ''
			}
		}
	});
	expect(expense.ok(), await expense.text()).toBe(true);
	for (const name of [first, second]) {
		await page.getByRole('checkbox', { name: `Выбрать „${name}“` }).check();
	}
	await page.getByRole('button', { name: 'Объединить выбранные' }).click();
	const dialog = page.getByRole('dialog', { name: 'Объединить значения' });
	await dialog.getByRole('radio', { name: new RegExp('^' + second) }).check();
	await expect.soft(dialog.getByRole('checkbox', { name: /Заменить/ })).toHaveCount(0);
	await expect.soft(dialog).toContainText(/в журнале/i);
	const [merge] = await Promise.all([
		page.waitForRequest(
			(r) => r.method() === 'POST' && r.url().endsWith('/dictionaries/cash_expense/merge')
		),
		dialog.getByRole('button', { name: 'Объединить', exact: true }).click()
	]);
	await expect(dialog).toBeHidden();
	expect(merge.postDataJSON()).toMatchObject({ in_orders: false });
	await expect(page.getByText('Заказов', { exact: true })).toHaveCount(0);
	await expect(page.getByRole('button', { name: first, exact: true })).toHaveCount(0);
	expect((await read(api, point)).items[0]?.category).toBe(first);
});

test('обрыв дозагрузки сохраняет журнал и сводку, отказ в доступе скрывает их', async ({
	page,
	api
}) => {
	const id = await makePoint(api, uniq('Приход'));
	const day = (await (await api.get('/api/v1/server-info')).json()).server_time.slice(0, 10);
	for (let i = 0; i < 101; i++) {
		const response = await api.post('/api/v1/cash', {
			data: {
				request_key: uniq(),
				operation: {
					kind: 'income',
					point_id: id,
					day,
					amount: 100,
					method: 'cash',
					category: 'Прочие поступления',
					contact: '',
					note: String(i)
				}
			}
		});
		expect(response.ok(), await response.text()).toBe(true);
	}
	// Исключаем фоновое чтение при открытии сокета, проверяем только страницы журнала.
	await page.routeWebSocket('**/api/v1/orders/events*', () => {});
	let attempts = 0;
	await page.route(
		(url) => url.pathname === '/api/v1/cash' && url.searchParams.get('offset') === '100',
		(route) => {
			attempts++;
			if (attempts === 1) return route.abort();
			if (attempts === 2) return route.continue();
			return route.fulfill({
				status: 403,
				json: { code: 'forbidden', message: 'Нет доступа к кассе' }
			});
		}
	);
	await page.goto('/cash?p=' + id);
	const summary = page.getByRole('region', { name: 'Остатки за период' });
	const rows = page.getByRole('table', { name: 'Операции кассы' }).locator('tbody tr');
	const more = page.getByRole('button', { name: /^Показать ещё/ });
	await expect(rows).toHaveCount(100);
	await more.click();
	const retry = page.getByRole('alert').getByRole('button', { name: 'Повторить' });
	await expect(retry).toBeVisible();
	await expect(summary).toBeVisible();
	await expect(rows).toHaveCount(100);
	await expect(more).toHaveCount(0);
	await retry.click();
	await expect(rows).toHaveCount(101);
	expect(attempts).toBe(2);

	await page.reload();
	await more.click();
	await expect(retry).toBeVisible();
	await expect(summary).toBeHidden();
	await expect(rows).toHaveCount(0);
});

// После навигации активный заголовок становится полужирным. Его ширина зависит от масштаба и ОС.
for (const scale of [0.9, 1.25, 1.5]) {
	test(`вкладки кассы не прокручиваются по вертикали и показывают фокус целиком · ${scale * 100}%`, async ({
		page
	}) => {
		await signInAdmin(page);
		await page.evaluate(
			(scale) => localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale })),
			scale
		);
		await page.goto('/cash?p=all');
		const list = page.getByRole('tablist');
		const first = list.getByRole('tab', { name: 'Журнал' });
		const last = list.getByRole('tab', { name: 'По сотрудникам' });
		await expect(first).toHaveAttribute('aria-selected', 'true');
		await page.evaluate(() => document.fonts.ready);
		const overflow = () => list.evaluate((el) => el.scrollHeight - el.clientHeight);
		expect.soft(await overflow()).toBeLessThanOrEqual(0);
		await page.setViewportSize({ width: 390, height: 844 });
		await expect(page.locator('html')).toHaveAttribute('data-width', 'xs');
		await expect(page.locator('html')).toHaveCSS('font-size', `${16 * scale}px`);
		expect.soft(await overflow()).toBeLessThanOrEqual(0);
		await expect(list).toHaveCSS('overflow-x', 'auto');
		expect(await list.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeGreaterThan(0);
		// При 150% вкладки ниже экрана. Оставляем место для более короткой сводки после переключения.
		await list.evaluate((el) => el.scrollIntoView({ block: 'nearest' }));
		await first.focus();
		const top = await list.evaluate((el) => el.getBoundingClientRect().top);
		for (const [key, tab] of [
			['End', last],
			['Home', first]
		] as const) {
			await page.keyboard.press(key);
			await expect(tab).toBeFocused();
			await expect(tab).toHaveAttribute('aria-selected', 'true');
			const state = await tab.evaluate((el) => {
				const style = getComputedStyle(el);
				const rect = el.getBoundingClientRect();
				const viewport = el.closest('[role=tablist]')!.getBoundingClientRect();
				return {
					clipped: Math.max(viewport.left - rect.left, rect.right - viewport.right),
					top: viewport.top,
					underline: style.borderBottomColor,
					line: parseFloat(style.borderBottomWidth),
					outline: style.outlineStyle,
					offset: parseFloat(style.outlineOffset),
					width: parseFloat(style.outlineWidth)
				};
			});
			expect.soft(state.clipped).toBeLessThanOrEqual(1);
			expect.soft(Math.abs(state.top - top)).toBeLessThanOrEqual(1);
			expect(state.underline).not.toBe('rgba(0, 0, 0, 0)');
			expect(state.line).toBeGreaterThan(0);
			expect(state.outline).toBe('solid');
			expect(state.width).toBeGreaterThan(0);
			expect.soft(state.offset).toBeLessThanOrEqual(-state.width);
		}
	});
}

test('Смена вкладки не перечитывает кассу', async ({ page }) => {
	await signInAdmin(page);
	// В ответ на ready касса обновляется независимо от вкладки. Здесь считаем только запросы навигации.
	await page.routeWebSocket('**/api/v1/orders/events*', () => {});
	await page.goto('/cash?p=all');
	await expect(page.getByRole('region', { name: 'Остатки за период' })).toBeVisible();
	const reads: URL[] = [];
	page.on('request', (req) => {
		const url = new URL(req.url());
		if (req.method() === 'GET' && url.pathname === '/api/v1/cash') reads.push(url);
	});
	for (const name of ['По способам', 'По точкам', 'Журнал']) {
		const tab = page.getByRole('tab', { name });
		await tab.click();
		await expect(tab).toHaveAttribute('aria-selected', 'true');
	}
	expect(reads).toHaveLength(0);
	await page.getByRole('button', { name: 'Фильтры' }).click();
	const changed = page.waitForResponse((response) => {
		const url = new URL(response.url());
		return url.pathname === '/api/v1/cash' && url.searchParams.get('method') === 'card';
	});
	await choose(page, 'Способ оплаты', 'Карта');
	await changed;
	await expect(page.getByRole('region', { name: 'Остатки за период' })).toBeVisible();
	expect(reads).toHaveLength(1);
});
