import type { DebtReport } from '$api/DebtReport';
import {
	expect,
	test as base,
	type APIRequestContext,
	type Locator,
	type Page
} from '@playwright/test';
import {
	createOrder,
	fetchOrder,
	fetchPayments,
	patchOrder,
	sessionToken,
	statusId,
	uniq
} from './support/api';
import { mod, signInAdmin, orderPanel as panelOf } from './support/ui';

const adminOrigin = 'http://127.0.0.1:4174';
const test = base.extend<{ admin: APIRequestContext }>({
	admin: async ({ page, playwright }, use) => {
		await signInAdmin(page);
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

const moneyOf = (scope: Locator) => scope.getByRole('region', { name: 'Деньги', exact: true });
const paymentRows = (money: Locator) =>
	money.getByRole('list', { name: 'Платежи', exact: true }).getByRole('listitem');
const listUrl = (model: string) => `/orders?q=${encodeURIComponent(model)}&chips=all`;

async function openPanel(page: Page, id: number, model: string) {
	await page.goto(listUrl(model));
	await page.getByRole('gridcell', { name: String(id), exact: true }).click();
	return panelOf(page, id);
}

async function prepaymentDialog(page: Page, money: Locator, id: number) {
	await money.getByRole('button', { name: 'Внести предоплату…' }).click();
	return page.getByRole('dialog', { name: `Предоплата по заказу № ${id}` });
}

async function takePayment(dialog: Locator, amount: string) {
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill(amount);
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	await expect(dialog).toBeHidden();
}

test.describe('Платежи с входом', () => {
	test.use({ baseURL: adminOrigin });

	test('предоплату можно внести частями из панели и карточки, даже пока цена не задана', async ({
		page,
		admin
	}) => {
		const order = await createOrder(admin, { model: uniq('Аванс') });
		const panel = await openPanel(page, order.id, order.model);
		const money = moneyOf(panel);
		const dialog = page.getByRole('dialog', { name: `Предоплата по заказу № ${order.id}` });
		const add = money.getByRole('button', { name: 'Внести предоплату…' });
		await expect(add).toBeEnabled();
		await expect(money).toContainText('Предоплата 0 ₽');
		await expect(money.getByRole('list', { name: 'Платежи' })).toHaveCount(0);
		await expect(panel.getByRole('region', { name: 'Платежи' })).toHaveCount(0);
		await expect(panel.getByRole('button', { name: 'Принять оплату…' })).toHaveCount(0);
		await add.click();
		await dialog.getByRole('radio', { name: 'Карта' }).check();
		await takePayment(dialog, '500');
		await expect(money).toContainText('Предоплата 500 ₽');
		await expect(money).toContainText('К оплате —');
		await expect(paymentRows(money)).toContainText('Карта');
		await money.getByRole('textbox', { name: 'Базовая цена' }).fill('4300');
		await money.getByRole('textbox', { name: 'Скидка' }).fill('92,89');
		await expect(money).toContainText('К оплате 3 707,11 ₽');
		await expect(panel.getByText('✓ Сохранено')).toBeVisible();

		await page.goto(`/orders/${order.id}`);
		const card = moneyOf(page.getByRole('main'));
		await expect(card).toContainText('Предоплата 500 ₽');
		await expect(paymentRows(card)).toHaveCount(1);
		await card.getByRole('button', { name: 'Внести предоплату…' }).click();
		await expect(dialog).toBeVisible();
		await expect(dialog.getByRole('textbox', { name: /^Сумма/ })).toHaveValue('');
		await takePayment(dialog, '700');
		await expect(paymentRows(card)).toHaveCount(2);
		await expect(page.getByRole('region', { name: 'Платежи' })).toHaveCount(0);
		await expect(card.getByRole('status', { name: 'Итого за заказ' })).toHaveCount(1);
		await expect(card).toContainText('Предоплата 1 200 ₽');
		await expect(card).toContainText('К оплате 3 007,11 ₽');
		const result = await fetchPayments(admin, order.id);
		expect(result.payments.map((p) => [p.stage, p.amount])).toEqual([
			['before_issue', 50_000],
			['before_issue', 70_000]
		]);
	});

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
		admin,
		browserName
	}) => {
		// В WebKit две выдачи, возврат в работу и сверка в карточке могут занять больше 30 секунд.
		if (browserName === 'webkit' && process.env.CI) test.setTimeout(60_000);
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
		const money = moneyOf(panel);
		const total = money.getByRole('status', { name: 'Итого за заказ' });
		await expect(paymentRows(money)).toHaveCount(1);
		await expect(total).toContainText('Предоплата 500 ₽');
		await expect(total).toContainText('К оплате 3 000 ₽');

		const dialog = await prepaymentDialog(page, money, id);
		const info = await (await admin.get('/api/v1/server-info')).json();
		await expect(dialog.getByRole('textbox', { name: /^День/ })).toHaveValue(
			info.server_time.slice(0, 10).split('-').reverse().join('.')
		);
		await expect(dialog.getByRole('combobox', { name: 'Кто принял' })).toHaveValue(me.name);
		await expect(dialog.getByRole('textbox', { name: /^Сумма/ })).toHaveValue('');
		await dialog.getByRole('combobox', { name: 'Кто принял' }).fill('Иванов');
		await dialog.getByRole('radio', { name: 'Карта' }).check();
		await dialog.getByLabel('Время оплаты').fill('00:00');
		await takePayment(dialog, '1000');
		const receipt = paymentRows(money).filter({ hasText: 'Иванов' });
		await expect(receipt).toContainText(/1\s000\s₽/);
		await expect(receipt).toContainText('Карта');
		await expect(receipt).toContainText('00:00');
		await expect(total).toContainText('Предоплата 1 500 ₽');
		await expect(total).toContainText('К оплате 2 000 ₽');
		await expect(panel).toContainText(/Принята оплата 1\s000\s₽[^·]*· Иванов/);
		const malfunction = 'Полосы на экране';
		await panel.getByRole('textbox', { name: 'Неисправность' }).fill(malfunction);
		await expect.poll(async () => (await fetchOrder(admin, id)).malfunction).toBe(malfunction);
		await expect(panel.getByText('✓ Сохранено')).toBeVisible();
		expect((await fetchOrder(admin, id)).prepayment).toBe(150_000);

		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		await expect(issue).toContainText(/К оплате\s*2\s000\s₽/);
		await expect(issue.getByRole('switch', { name: 'Принять оплату' })).toHaveCount(0);
		await expect(issue.getByRole('textbox', { name: 'Платит сейчас' })).toHaveValue(/^2\s000$/);
		const methods = issue.getByRole('radiogroup', { name: 'Способ оплаты' });
		await expect(methods.getByRole('radio', { checked: true })).toHaveCount(0);
		await expect(methods).toHaveAccessibleDescription('Выберите способ оплаты');
		await expect(issue.getByRole('button', { name: 'Выдать без печати' })).toBeDisabled();
		await expect(issue.getByRole('button', { name: 'Выдать и напечатать' })).toBeDisabled();
		await page.keyboard.press(`${await mod(page)}+Enter`);
		await expect(issue).toBeVisible();
		expect((await fetchPayments(admin, id)).paid).toBe(150_000);
		for (const [name, color] of [
			['Наличные', '--success-text'],
			['Карта', '--info-text'],
			['Перевод', '--warning-text']
		] as const) {
			await methods.getByRole('radio', { name }).check();
			// Приводим и цвет SVG, и цвет из темы к одному формату браузера.
			const icons = await methods.getByRole('radio').evaluateAll(
				(buttons, token) =>
					buttons.map((button) => {
						const icon = button.closest('label')!.querySelector('svg')!;
						const style = getComputedStyle(icon);
						const ctx = document.createElement('canvas').getContext('2d')!;
						ctx.fillStyle = style.color;
						const actual = ctx.fillStyle;
						ctx.fillStyle = style
							.getPropertyValue(button.matches(':checked') ? token : '--text-3')
							.trim();
						return { actual, expected: ctx.fillStyle };
					}),
				color
			);
			expect(icons).toHaveLength(3);
			for (const icon of icons) expect(icon.actual).toBe(icon.expected);
			expect(new Set(icons.map((icon) => icon.actual)).size).toBe(2);
		}
		await expect(issue.getByLabel('Время оплаты')).toHaveCount(0);
		await issue.getByRole('button', { name: 'Указать другое время оплаты' }).click();
		await issue.getByLabel('Время оплаты').fill('00:00');
		await issue.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
		await expect(issue).toBeHidden();
		await expect(total).toContainText('из них предоплата 1 500 ₽');
		await expect(total).toContainText('Оплачено 3 500 ₽');
		await expect(total).toContainText('К оплате 0 ₽');
		await expect(paymentRows(money)).toHaveCount(3);
		await expect(money.getByRole('button', { name: 'Внести предоплату…' })).toHaveCount(0);
		await expect(money.getByRole('button', { name: 'Принять оплату…' })).toBeEnabled();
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
		await expect(total).toContainText('Предоплата 3 500 ₽');
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		await expect(issue).toContainText(/К оплате\s*0\s₽/);
		await expect(issue.getByRole('switch', { name: 'Принять оплату' })).toHaveCount(0);
		await expect(issue.getByRole('textbox', { name: 'Платит сейчас' })).toHaveCount(0);
		await issue.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
		await expect(issue).toBeHidden();
		const reissued = await fetchPayments(admin, id);
		expect(reissued.payments).toEqual(before.payments);
		expect(reissued.paid).toBe(before.paid);
		expect(reissued.prepayment).toBe(before.prepayment);
		expect(reissued.settlement?.kind).toBe('settled');

		await receipt.getByRole('button', { name: 'Удалить платёж' }).click();
		const confirm = page.getByRole('alertdialog');
		await expect(confirm).toContainText(/Удалить платёж 1\s000\s₽ от/);
		await confirm.getByRole('button', { name: 'Удалить', exact: true }).click();
		await expect(paymentRows(money)).toHaveCount(2);
		await expect(total).toContainText('Предоплата 2 500 ₽');
		await expect(total).toContainText('Расчётный остаток 1 000 ₽');
		await expect(money).toContainText('Требует сверки');

		await page.goto(`/orders/${id}`);
		const card = moneyOf(page.getByRole('main'));
		await expect(card).toContainText('Предоплата 2 500 ₽');
		await expect(card).toContainText('Расчётный остаток 1 000 ₽');
		await card.getByRole('button', { name: 'Принять оплату…' }).click();
		const payment = page.getByRole('dialog', { name: `Оплата по заказу № ${id}` });
		await expect(payment.getByRole('textbox', { name: /^Сумма/ })).toHaveValue(/^1\s000$/);
		await takePayment(payment, '100');
		await expect(page.getByRole('region', { name: 'История изменений' })).toContainText(
			/Принята оплата 100\s₽/
		);
		await page.setViewportSize({ width: 900, height: 800 });
		await expect(page.getByRole('tab', { name: 'Заказ' })).toHaveAttribute('aria-selected', 'true');
		await expect(card).toContainText('Оплачено 2 600 ₽');
		await expect(card).toContainText('из них предоплата 2 500 ₽');
		await expect(card).toContainText('Расчётный остаток 900 ₽');
		await card.getByRole('button', { name: 'Учесть в долгах…' }).click();
		const decision = page.getByRole('dialog', { name: `Сверка по заказу № ${id}` });
		await decision.getByRole('textbox', { name: /Основание/ }).fill(uniq('Подтверждение'));
		await decision.getByRole('button', { name: /Подтвердить/ }).click();
		await expect(card).toContainText('Долг 900 ₽');
		expect((await fetchPayments(admin, id)).paid).toBe(260_000);
	});

	for (const payment of [0, 200_000]) {
		test(`выдача в долг, платёж ${payment / 100} ₽, подтверждение и остаток клиента`, async ({
			page,
			admin
		}) => {
			const clientName = uniq('Сервис');
			const model = uniq('Модель');
			const ready = await statusId(admin, 'Готов');
			const { id, client_id } = await createOrder(admin, {
				clientName,
				model,
				master: 'Тестов',
				status_id: ready,
				prepayment: 250_000
			});
			await patchOrder(admin, id, { final_price: 878_900, work_done: 'Чистка' });
			const panel = await openPanel(page, id, model);
			await panel.getByRole('button', { name: /^Выдать/ }).click();
			const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
			const amount = issue.getByRole('textbox', { name: 'Платит сейчас' });
			await expect(amount).toHaveValue(/^6\s289$/);
			const submit = issue.getByRole('button', { name: 'Выдать без печати' });
			const writes: string[] = [];
			page.on('request', (req) => {
				const path = new URL(req.url()).pathname;
				if (
					path.startsWith(`/api/v1/orders/${id}`) &&
					(req.method() !== 'GET' || path.includes('/documents/'))
				)
					writes.push(path);
			});
			if (payment) {
				await amount.fill(String(payment / 100));
				await issue.getByRole('radio', { name: 'Карта' }).check();
			} else await issue.getByRole('button', { name: 'Без оплаты' }).click();
			await issue.getByRole('button', { name: 'Выдать и напечатать' }).click();
			const question = page.getByRole('alertdialog', { name: 'Выдать заказ в долг?' });
			await expect(question).toContainText(clientName);
			await expect(question).toContainText(
				payment ? 'Долг клиента 4 289 ₽' : 'Долг клиента 6 289 ₽'
			);
			await page.keyboard.press('ControlOrMeta+Enter');
			await expect(question).toBeVisible();
			await question.getByRole('button', { name: 'Вернуться к оплате' }).click();
			await expect(question).toBeHidden();
			expect(writes).toEqual([]);
			expect((await fetchOrder(admin, id)).issued_at).toBeNull();
			expect((await fetchPayments(admin, id)).paid).toBe(250_000);
			if (!payment) await amount.clear();
			await submit.click();
			if (!payment) await expect(question).toContainText('Сумма оплаты не указана');
			await question.getByRole('button', { name: 'Выдать в долг' }).click();
			await expect(issue).toBeHidden();
			expect(writes.filter((path) => path.endsWith('/issue'))).toHaveLength(1);
			expect(writes.some((path) => path.includes('/documents/'))).toBe(false);
			expect((await fetchOrder(admin, id)).settlement?.kind).toBe('collectible');
			const payments = await fetchPayments(admin, id);
			expect(payments.paid).toBe(250_000 + payment);
			expect(payments.payments).toHaveLength(payment ? 2 : 1);
			if (payment)
				expect(payments.payments.at(-1)).toMatchObject({
					stage: 'at_issue',
					amount: payment,
					payment_method: 'card'
				});
			const debts: DebtReport = await (await admin.get('/api/v1/reports/debts')).json();
			const client = debts.clients.find((item) => item.client_id === client_id);
			expect(client).toMatchObject({
				total: 628_900 - payment,
				orders: [{ id, remaining: 628_900 - payment }]
			});
		});
	}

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
		const amount = issue.getByRole('textbox', { name: 'Платит сейчас' });
		await expect(amount).toHaveValue(/^3\s000$/);
		await issue.getByRole('radio', { name: 'Наличные' }).check();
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
		// Другое рабочее место выдаёт через API без подстановки гарантии из окна.
		const ready = await patchOrder(admin, id, {
			final_price: 300_000,
			work_done: 'Чистка',
			warranty: '30 дней'
		});
		const panel = await openPanel(page, id, model);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		await expect(issue.getByRole('textbox', { name: 'Платит сейчас' })).toHaveValue(/^3\s000$/);
		await issue.getByRole('radio', { name: 'Наличные' }).check();
		const other = await admin.post(`/api/v1/orders/${id}/issue?version=${ready.version}`, {
			data: { expected_paid: 0, settlement: { kind: 'collectible' } }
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
		const amount = issue.getByRole('textbox', { name: 'Платит сейчас' });
		await expect(amount).toHaveValue(/^3\s000$/);
		await work.fill('Чистка и настройка');
		await issue.getByRole('radio', { name: 'Наличные' }).check();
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
		// Другое рабочее место выдаёт через API без подстановки гарантии из окна.
		const ready = await patchOrder(admin, id, {
			final_price: 300_000,
			work_done: 'Чистка',
			warranty: '30 дней'
		});
		const panel = await openPanel(page, id, model);
		await panel.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
		const draft = uniq('Замена разъёма');
		await issue.getByRole('textbox', { name: /^Выполненные работы/ }).fill(draft);
		await issue.getByRole('radio', { name: 'Наличные' }).check();
		const other = await admin.post(`/api/v1/orders/${id}/issue?version=${ready.version}`, {
			data: { expected_paid: 0, settlement: { kind: 'collectible' } }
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
		await takePayment(await prepaymentDialog(page, moneyOf(panel), id), '200');
		await page.keyboard.press('Escape');
		await expect(panel).toBeHidden();
		await expect(paid).toContainText('500');
		await expect(due).toContainText('400');
	});
});

test('платёж без входа сохраняет пустое имя и сверяется по ключу после обрыва', async ({
	page,
	request
}) => {
	const model = uniq('Модель');
	const { id } = await createOrder(request, { model });
	const panel = await openPanel(page, id, model);
	const money = moneyOf(panel);
	const dialog = await prepaymentDialog(page, money, id);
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
	await takePayment(dialog, '100');
	await expect(money).toContainText('Платёж сохранён');
	await expect(paymentRows(money)).toContainText(/100\s₽/);
	expect((await fetchPayments(request, id)).payments).toMatchObject([
		{ amount: 10_000, received_by: '' }
	]);
});

test('платёж, отменённый на другом компьютере до восстановления связи, не вносится повторно', async ({
	page,
	request
}) => {
	const model = uniq('Модель');
	const { id } = await createOrder(request, { model });
	const panel = await openPanel(page, id, model);
	const money = moneyOf(panel);
	const dialog = await prepaymentDialog(page, money, id);
	let writes = 0;
	// При первой сверке связь ещё не восстановилась.
	await page.route(`**/api/v1/orders/${id}/payments/status`, (route) => route.abort(), {
		times: 1
	});
	await page.route(`**/api/v1/orders/${id}/payments`, async (route) => {
		if (route.request().method() !== 'POST') return route.fallback();
		writes++;
		const saved = await route.fetch();
		expect(saved.ok()).toBe(true);
		const { payments } = await fetchPayments(request, id);
		expect(payments).toHaveLength(1);
		const removed = await request.delete(`/api/v1/orders/${id}/payments/${payments[0]!.id}`, {
			data: {}
		});
		expect(removed.ok()).toBe(true);
		await route.abort();
	});
	await dialog.getByRole('textbox', { name: /^Сумма/ }).fill('100');
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	await expect(dialog.getByRole('button', { name: /Проверить платёж/ })).toBeVisible();
	await page.evaluate(() => window.dispatchEvent(new Event('online')));
	await expect(dialog).toBeHidden();
	await expect(money).toContainText('Платёж отменён');
	expect(writes).toBe(1);
	expect((await fetchPayments(request, id)).payments).toHaveLength(0);
});
