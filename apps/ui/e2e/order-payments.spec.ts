import {
	expect,
	test as base,
	type APIRequestContext,
	type Locator,
	type Page
} from '@playwright/test';
import {
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	createOrder,
	fetchOrder,
	fetchPayments,
	patchOrder,
	sessionToken,
	statusId,
	uniq
} from './support/api';

const adminOrigin = 'http://127.0.0.1:4174';
const test = base.extend<{ admin: APIRequestContext }>({
	admin: async ({ page, playwright }, use) => {
		await page.goto('/login');
		await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
		await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
		await page.getByRole('button', { name: 'Войти' }).click();
		await expect(page).toHaveURL(/\/orders/);
		const token = await sessionToken(page);
		expect(token).toBeTruthy();
		const api = await playwright.request.newContext({
			baseURL: adminOrigin,
			extraHTTPHeaders: { Authorization: `Bearer ${token}` }
		});
		try {
			await use(api);
		} finally {
			await api.dispose();
		}
	}
});

test.use({ viewport: { width: 1280, height: 720 }, screen: { width: 1280, height: 720 } });

const panelOf = (page: Page, id: number) =>
	page.getByRole('dialog', { name: new RegExp(`^№ ${id}(?!\\d)`) });
const blockOf = (scope: Locator) => scope.getByRole('region', { name: 'Платежи', exact: true });
const listUrl = (model: string) => `/orders?q=${encodeURIComponent(model)}&chips=all`;

async function openPanel(page: Page, id: number, model: string) {
	await page.goto(listUrl(model));
	await page.getByRole('gridcell', { name: String(id), exact: true }).click();
	return panelOf(page, id);
}

async function paymentDialog(page: Page, block: Locator, id: number) {
	await block.getByRole('button', { name: /^Принять оплату/ }).click();
	return page.getByRole('dialog', { name: `Оплата по заказу № ${id}` });
}

async function takePayment(dialog: Locator, amount: string) {
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill(amount);
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	await expect(dialog).toBeHidden();
}

test.describe('Платежи с входом', () => {
	test.use({ baseURL: adminOrigin });

	test('бесплатный отказ без мастера сохраняет предоплату и не списывает её автоматически', async ({
		page,
		admin
	}) => {
		const model = uniq('Отказ');
		const { id } = await createOrder(admin, {
			model,
			prepayment: 50_000,
			status_id: await statusId(admin, 'Готов')
		});
		await patchOrder(admin, id, {
			final_price: 350_000,
			warranty: '90 дней',
			work_done: 'Разборка'
		});
		const panel = await openPanel(page, id, model);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		await issue.getByRole('combobox', { name: 'Результат' }).click();
		await page.getByRole('option', { name: 'Отказ клиента' }).click();
		await issue.getByRole('textbox', { name: /Причина отказа/ }).fill('Не устроила цена');
		await expect(issue).toContainText(/К возврату\s*500\s₽/);
		await expect(issue.getByRole('switch', { name: 'Принять оплату' })).toHaveCount(0);
		await issue.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
		await expect(issue).toBeHidden();
		expect(await fetchOrder(admin, id)).toMatchObject({
			work_done: 'Без ремонта\nОтказ клиента. Не устроила цена',
			final_price: 0,
			warranty: 'Без гарантии',
			prepayment: 50_000,
			master_user_id: null,
			issued_at: expect.any(String)
		});
		expect((await fetchPayments(admin, id)).payments).toHaveLength(1);
	});

	test('поступления включают предоплаты до выдачи и старые платежи без способа', async ({
		page,
		admin
	}) => {
		const made = await admin.post('/api/v1/service-points', { data: { name: uniq('Касса') } });
		expect(made.ok(), await made.text()).toBe(true);
		const pointId = (await made.json()).id;
		await createOrder(admin, {
			model: uniq('Модель'),
			service_point_id: pointId,
			prepayment: 12345,
			payment_method: 'card',
			payment_time: '00:00:00'
		});
		await createOrder(admin, {
			model: uniq('Модель'),
			service_point_id: pointId,
			prepayment: 20000
		});
		await page.goto(`/reports?p=${pointId}&period=all`);
		await page.getByRole('tab', { name: 'Поступления' }).click();
		await expect(page).toHaveURL(/tab=receipts/);
		const table = page.getByRole('table', { name: 'Поступления за период' });
		const total = table.getByRole('row', { name: /^Итого/ });
		await expect(total.getByRole('cell')).toHaveText([
			'0 ₽',
			'123,45 ₽',
			'0 ₽',
			'200 ₽',
			'323,45 ₽'
		]);
		await page.reload();
		await expect(table.getByRole('columnheader', { name: 'Не указан' })).toBeVisible();
	});

	test('payments are taken, issued with the rest and survive a second issue', async ({
		page,
		admin
	}) => {
		const model = uniq('Модель');
		const { id } = await createOrder(admin, {
			model,
			prepayment: 50_000,
			master: 'Тестов',
			status_id: await statusId(admin, 'Готов')
		});
		await patchOrder(admin, id, { final_price: 350_000, work_done: 'Замена экрана' });
		const me = await (await admin.get('/api/v1/auth/me')).json();
		const panel = await openPanel(page, id, model);
		const block = blockOf(panel);
		await expect(block.getByRole('listitem')).toHaveCount(1);
		await expect(block).toContainText(/Оплачено\s*500\s₽/);
		await expect(block).toContainText(/Остаток\s*3\s000\s₽/);

		const dialog = await paymentDialog(page, block, id);
		const info = await (await admin.get('/api/v1/server-info')).json();
		await expect(dialog.getByRole('textbox', { name: /^День/ })).toHaveValue(
			info.server_time.slice(0, 10).split('-').reverse().join('.')
		);
		await expect(dialog.getByRole('combobox', { name: 'Кто принял' })).toHaveValue(me.name);
		await expect(dialog.getByRole('textbox', { name: /^Сумма/ })).toHaveValue(/^3\s000$/);
		await dialog.getByRole('combobox', { name: 'Кто принял' }).fill('Иванов');
		await dialog.getByRole('radio', { name: 'Карта' }).check();
		await dialog.getByLabel('Время оплаты').fill('00:00');
		await takePayment(dialog, '1000');
		const receipt = block.getByRole('listitem').filter({ hasText: 'Иванов' });
		await expect(receipt).toContainText(/1\s000\s₽/);
		await expect(receipt).toContainText('Карта');
		await expect(receipt).toContainText('00:00');
		await expect(block).toContainText(/Оплачено\s*1\s500\s₽/);
		await expect(block).toContainText(/Остаток\s*2\s000\s₽/);
		await expect(panel).toContainText(/Принята оплата 1\s000\s₽[^·]*· Иванов/);
		const malfunction = 'Полосы на экране';
		await panel.getByRole('textbox', { name: 'Неисправность' }).fill(malfunction);
		await expect.poll(async () => (await fetchOrder(admin, id)).malfunction).toBe(malfunction);
		await expect(panel.getByText('✓ Сохранено')).toBeVisible();
		expect((await fetchOrder(admin, id)).prepayment).toBe(150_000);

		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		await expect(issue).toContainText(/К оплате\s*2\s000\s₽/);
		await expect(issue.getByRole('switch', { name: 'Принять оплату' })).toBeChecked();
		await expect(issue.getByRole('textbox', { name: 'Сумма оплаты' })).toHaveValue(/^2\s000$/);
		await issue.getByRole('radio', { name: 'Перевод' }).check();
		await issue.getByLabel('Время оплаты').fill('00:00');
		await issue.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
		await expect(issue).toBeHidden();
		await expect(block).toContainText(/Оплачено\s*3\s500\s₽/);
		await expect(block).toContainText(/Остаток\s*0\s₽/);
		expect((await fetchPayments(admin, id)).payments.at(-1)).toMatchObject({
			amount: 200_000,
			stage: 'at_issue',
			payment_method: 'transfer',
			payment_time: '00:00:00'
		});

		await panel.getByRole('button', { name: 'Ещё действия' }).click();
		await page.getByRole('menuitem', { name: 'Вернуть в работу…' }).click();
		const back = page.getByRole('dialog', { name: 'Вернуть в работу' });
		await expect(back.getByRole('combobox', { name: 'Статус' })).toHaveText('Готов');
		await expect
			.poll(() => back.evaluate((node) => node.contains(document.activeElement)))
			.toBe(true);
		await page.keyboard.press('ControlOrMeta+Enter');
		await expect(back).toBeHidden();
		const before = await fetchPayments(admin, id);
		expect(before.prepayment).toBe(350_000);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		await expect(issue).toContainText(/К оплате\s*0\s₽/);
		await expect(issue.getByRole('switch', { name: 'Принять оплату' })).toHaveCount(0);
		await expect(issue.getByRole('textbox', { name: 'Сумма оплаты' })).toHaveCount(0);
		await issue.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
		await expect(issue).toBeHidden();
		expect(await fetchPayments(admin, id)).toEqual(before);

		await receipt.getByRole('button', { name: 'Удалить платёж' }).click();
		const confirm = page.getByRole('alertdialog');
		await expect(confirm).toContainText(/Удалить платёж 1\s000\s₽ от/);
		await confirm.getByRole('button', { name: 'Удалить', exact: true }).click();
		await expect(block).toContainText(/Оплачено\s*2\s500\s₽/);
		await expect(block).toContainText(/Остаток\s*1\s000\s₽/);

		await page.goto(`/orders/${id}`);
		const card = blockOf(page.getByRole('main'));
		await expect(card).toContainText(/Оплачено\s*2\s500\s₽/);
		await expect(card).toContainText(/Остаток\s*1\s000\s₽/);
		await takePayment(await paymentDialog(page, card, id), '100');
		await expect(page.getByRole('region', { name: 'История изменений' })).toContainText(
			/Принята оплата 100\s₽/
		);
		await page.setViewportSize({ width: 900, height: 800 });
		await expect(page.getByRole('tab', { name: 'Заказ' })).toHaveAttribute('aria-selected', 'true');
		await expect(card).toContainText(/Оплачено\s*2\s600\s₽/);
	});

	test('issue rechecks the balance when another terminal takes a payment', async ({
		page,
		admin
	}) => {
		const model = uniq('Модель');
		const ready = await statusId(admin, 'Готов');
		const { id } = await createOrder(admin, { model, master: 'Тестов', status_id: ready });
		await patchOrder(admin, id, { final_price: 300_000, work_done: 'Чистка' });
		const panel = await openPanel(page, id, model);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		const amount = issue.getByRole('textbox', { name: 'Сумма оплаты' });
		await expect(amount).toHaveValue(/^3\s000$/);
		const info = await (await admin.get('/api/v1/server-info')).json();
		const other = await admin.post(`/api/v1/orders/${id}/payments`, {
			data: {
				day: info.server_time.slice(0, 10),
				amount: 100_000,
				received_by: 'Иванов',
				request_key: uniq('pay')
			}
		});
		expect(other.ok(), await other.text()).toBe(true);
		await page.keyboard.press('ControlOrMeta+Enter');
		await expect(amount).toHaveValue(/^2\s000$/);
		expect((await fetchOrder(admin, id)).status_id).toBe(ready);
		expect((await fetchPayments(admin, id)).payments).toHaveLength(1);
		await expect(page.getByRole('dialog', { name: /^Акт выдачи/ })).toHaveCount(0);
		await issue.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
		await expect(issue).toBeHidden();
		const result = await fetchPayments(admin, id);
		expect(result.paid).toBe(300_000);
		expect(result.payments.map((p) => p.amount)).toEqual([100_000, 200_000]);
	});

	test('повторная выдача с другого рабочего места не записывает оплату и не предлагает отменить чужую выдачу', async ({
		page,
		admin
	}) => {
		const model = uniq('Модель');
		const { id } = await createOrder(admin, {
			model,
			master: 'Тестов',
			status_id: await statusId(admin, 'Готов')
		});
		const ready = await patchOrder(admin, id, { final_price: 300_000, work_done: 'Чистка' });
		const panel = await openPanel(page, id, model);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		await expect(issue.getByRole('textbox', { name: 'Сумма оплаты' })).toHaveValue(/^3\s000$/);
		const other = await admin.post(`/api/v1/orders/${id}/issue?version=${ready.version}`, {
			data: {}
		});
		await expect(other).toBeOK();
		await page.keyboard.press('ControlOrMeta+Enter');
		await expect(issue).toBeHidden();
		const notices = page.getByRole('status', { name: 'Уведомления' });
		await expect(notices).toContainText(`Заказ № ${id} уже выдан`);
		await expect(notices.getByRole('button', { name: 'Отменить' })).toHaveCount(0);
		expect((await fetchPayments(admin, id)).paid).toBe(0);
		expect((await fetchOrder(admin, id)).version).toBe(ready.version + 1);
	});

	test('после изменения цены коллегой выдача ждёт подтверждения и сохраняет введённую работу', async ({
		page,
		admin
	}) => {
		const model = uniq('Модель');
		const ready = await statusId(admin, 'Готов');
		const { id } = await createOrder(admin, { model, master: 'Тестов', status_id: ready });
		await patchOrder(admin, id, { final_price: 300_000, work_done: 'Чистка' });
		const panel = await openPanel(page, id, model);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		const work = issue.getByRole('textbox', { name: /^Выполненные работы/ });
		const amount = issue.getByRole('textbox', { name: 'Сумма оплаты' });
		await expect(amount).toHaveValue(/^3\s000$/);
		await work.fill('Чистка и настройка');
		await patchOrder(admin, id, { final_price: 250_000 });
		await page.keyboard.press('ControlOrMeta+Enter');
		await expect(issue).toContainText('Заказ изменили');
		await expect(work).toHaveValue('Чистка и настройка');
		await expect(amount).toHaveValue(/^2\s500$/);
		expect((await fetchOrder(admin, id)).status_id).toBe(ready);
		expect((await fetchPayments(admin, id)).paid).toBe(0);
		await expect(page.getByRole('dialog', { name: /^Акт выдачи/ })).toHaveCount(0);
		await issue.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
		await expect(issue).toBeHidden();
		expect((await fetchPayments(admin, id)).paid).toBe(250_000);
		expect((await fetchOrder(admin, id)).work_done).toBe('Чистка и настройка');
	});

	test('если коллега успел выдать заказ, своё несохранённое описание можно скопировать', async ({
		page,
		admin
	}) => {
		const model = uniq('Модель');
		const { id } = await createOrder(admin, {
			model,
			master: 'Тестов',
			status_id: await statusId(admin, 'Готов')
		});
		const ready = await patchOrder(admin, id, { final_price: 300_000, work_done: 'Чистка' });
		const panel = await openPanel(page, id, model);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		const draft = uniq('Замена разъёма');
		await issue.getByRole('textbox', { name: /^Выполненные работы/ }).fill(draft);
		const other = await admin.post(`/api/v1/orders/${id}/issue?version=${ready.version}`, {
			data: {}
		});
		await expect(other).toBeOK();
		await page.keyboard.press('ControlOrMeta+Enter');
		await expect(issue).toContainText('уже выдан');
		await expect(issue).toContainText(draft);
		await expect(issue.getByRole('button', { name: /^Выдать/ })).toHaveCount(0);
		await page.keyboard.press('ControlOrMeta+Enter');
		await expect(issue).toBeVisible();
		await issue.getByText('Закрыть', { exact: true }).click();
		await expect(issue).toBeHidden();
		expect((await fetchOrder(admin, id)).work_done).toBe('Чистка');
		expect((await fetchPayments(admin, id)).paid).toBe(0);
	});

	test('при удалении полной предоплаты коллегой заказ не выдаётся в долг без проверки остатка', async ({
		page,
		admin
	}) => {
		const model = uniq('Модель');
		const ready = await statusId(admin, 'Готов');
		const { id } = await createOrder(admin, {
			model,
			master: 'Тестов',
			status_id: ready,
			prepayment: 300_000
		});
		await patchOrder(admin, id, { final_price: 300_000, work_done: 'Чистка' });
		const panel = await openPanel(page, id, model);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		await expect(issue).toContainText(/К оплате\s*0\s₽/);
		const paid = (await fetchPayments(admin, id)).payments[0]!;
		const response = await admin.delete(`/api/v1/orders/${id}/payments/${paid.id}`, {
			headers: { 'Content-Type': 'application/json' }
		});
		await expect(response).toBeOK();
		await page.keyboard.press('ControlOrMeta+Enter');
		await expect(issue).toContainText(/К оплате\s*3\s000\s₽/);
		expect((await fetchOrder(admin, id)).status_id).toBe(ready);
		expect((await fetchPayments(admin, id)).paid).toBe(0);
	});

	test('the list shows Оплачено and Остаток after a payment', async ({ page, admin }) => {
		const model = uniq('Модель');
		const { id } = await createOrder(admin, { model, prepayment: 30_000 });
		await patchOrder(admin, id, { final_price: 90_000 });
		await page.goto(listUrl(model));
		const grid = page.getByRole('grid', { name: 'Заказы' });
		await grid.getByRole('button', { name: 'Колонки' }).click();
		for (const name of ['Оплачено', 'Остаток'])
			await page.getByRole('checkbox', { name, exact: true }).check();
		await page.keyboard.press('Escape');
		await expect
			.poll(() => new URL(page.url()).searchParams.get('columns')?.split(','))
			.toEqual(expect.arrayContaining(['paid', 'remaining']));
		const headers = (await grid.getByRole('columnheader').allInnerTexts()).map((s) => s.trim());
		const idCell = page.getByRole('gridcell', { name: String(id), exact: true });
		const cells = grid.getByRole('row').filter({ has: idCell }).getByRole('gridcell');
		const paid = cells.nth(headers.indexOf('Оплачено'));
		const due = cells.nth(headers.indexOf('Остаток'));
		await expect(paid).toContainText('300');
		await expect(due).toContainText('600');
		await idCell.click();
		const panel = panelOf(page, id);
		await takePayment(await paymentDialog(page, blockOf(panel), id), '200');
		await page.keyboard.press('Escape');
		await expect(panel).toBeHidden();
		await expect(paid).toContainText('500');
		await expect(due).toContainText('400');
	});
});

test('an open-mode payment keeps an empty receiver and a lost reply can be retried', async ({
	page,
	request
}) => {
	const model = uniq('Модель');
	const { id } = await createOrder(request, { model });
	const panel = await openPanel(page, id, model);
	const block = blockOf(panel);
	const dialog = await paymentDialog(page, block, id);
	await expect(dialog.getByRole('combobox', { name: 'Кто принял' })).toHaveValue('');
	// Сервер принял платёж, но первый ответ до кассира не дошёл.
	await page.route(
		`**/api/v1/orders/${id}/payments`,
		async (route) => {
			const saved = await route.fetch();
			expect(saved.ok()).toBe(true);
			await route.abort();
		},
		{ times: 1 }
	);
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('100');
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	await expect(dialog).toContainText('Нет связи с сервером');
	await takePayment(dialog, '100');
	await expect(block.getByRole('listitem')).toContainText(/100\s₽/);
	expect((await fetchPayments(request, id)).payments).toMatchObject([
		{ amount: 10_000, received_by: '' }
	]);
});
