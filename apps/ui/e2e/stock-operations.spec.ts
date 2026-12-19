import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import type { CashBook } from '$api/CashBook';
import type { StockItem } from '$api/StockItem';
import type { StockReport } from '$api/StockReport';
import { uniq } from './support/api';

async function fixture(api: APIRequestContext) {
	const pointName = uniq('Приёмка');
	const created = await api.post('/api/v1/service-points', { data: { name: pointName } });
	await expect(created).toBeOK();
	const point = (await created.json()).id as number;
	const name = uniq('Плата MAIN');
	const added = await api.post('/api/v1/stock', {
		data: { name, price: 150000, quantity: 3, service_point_id: point }
	});
	await expect(added).toBeOK();
	const item: StockItem = await added.json();
	async function read<T>(path: string) {
		const res = await api.get('/api/v1/' + path);
		await expect(res).toBeOK();
		return (await res.json()) as T;
	}
	return {
		point,
		pointName,
		name,
		id: item.id,
		stock: () => read<StockItem>('stock/' + item.id),
		report: () => read<StockReport>('reports/stock?point_id=' + point),
		cash: () => read<CashBook>('cash?point_id=' + point)
	};
}

async function choose(page: Page, field: string, value: string) {
	await page.getByRole('combobox', { name: field, exact: true }).click();
	await page.getByRole('option', { name: value, exact: true }).click();
}

async function startReturn(page: Page) {
	await page
		.getByRole('button', { name: /Уменьшить остаток/ })
		.first()
		.click();
	const form = page.getByRole('dialog', { name: 'Списание', exact: true });
	await choose(page, 'Причина', 'Возврат поставщику');
	await expect(form.getByRole('combobox', { name: 'Результат' })).toHaveText(
		'Ждём деньги или замену'
	);
	return form;
}

test('Возврат в точке, частичное возмещение и общая отмена из отчёта', async ({
	page,
	request
}) => {
	const f = await fixture(request);
	await page.goto('/stock?item=' + f.id);
	const form = await startReturn(page);
	await choose(page, 'Результат', 'Деньги получены');
	await form.getByRole('textbox', { name: /Получено/ }).fill('1200');
	await form.getByRole('radio', { name: 'Перевод' }).click();
	const note = uniq('Гарантия поставщика');
	await form.getByRole('textbox', { name: 'Примечание' }).fill(note);
	await expect(form).toContainText(/Потери\s*300\s₽/);
	await form.getByRole('button', { name: 'Вернуть поставщику' }).click();
	await expect(form).toBeHidden();
	expect((await f.stock()).quantity).toBe(2);
	const report = await f.report();
	expect(report.totals).toMatchObject({ removed: 1, refunds: 120000, losses: 30000 });
	const operation = report.items[0]!;
	expect(operation).toMatchObject({
		kind: 'supplier_refund',
		point_id: f.point,
		can_reverse: true
	});
	const cash = await f.cash();
	expect(cash.total).toBe(1);
	expect(cash.items[0]).toMatchObject({
		kind: 'income',
		method: 'transfer',
		amount: 120000,
		can_reverse: false
	});
	await page.goto('/cash?p=' + f.point);
	await expect(page.getByText('Возврат от поставщика', { exact: true }).first()).toBeVisible();
	await expect(page.getByText(new RegExp(note)).first()).toBeVisible();
	await page.goto('/reports');
	await page.getByRole('tab', { name: 'Склад', exact: true }).click();
	await choose(page, 'Точка', f.pointName);
	await expect(page).toHaveURL(new RegExp('tab=stock.*p=' + f.point + '(?:&|$)'));
	const totals = page.getByRole('region', { name: 'Итоги склада' });
	await expect(totals).toContainText(/Потери\s*300\s₽/);
	await expect(totals).toContainText(/Возмещения\s*1\s200\s₽/);
	await page
		.getByRole('button', { name: 'Отменить операцию №' + operation.id, exact: true })
		.click();
	const undo = page.getByRole('dialog', { name: /Отменить операцию/ });
	const confirm = undo.getByRole('button', { name: 'Подтвердить отмену' });
	await expect(confirm).toBeDisabled();
	await undo.getByRole('textbox', { name: /Причина отмены/ }).fill('Выбран другой артикул');
	await confirm.click();
	await expect(undo).toBeHidden();
	await expect(totals).toContainText(/Потери\s*0\s₽/);
	await expect(page.getByText(new RegExp('Отмена №' + operation.id))).toBeVisible();
	await expect(page.getByRole('button', { name: /Отменить операцию/ })).toHaveCount(0);
	expect((await f.stock()).quantity).toBe(3);
	expect((await f.cash()).totals.closing).toBe(0);
	await page.getByRole('link', { name: f.name, exact: true }).first().click();
	await expect(page.getByRole('region', { name: 'Остатки и хранение' })).toContainText(
		'Всего 3 шт.'
	);
});

test('С телефона откладывают возврат и закрывают его после смены цены, замена возвращается в ту же точку', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	const f = await fixture(request);
	await page.goto('/stock?item=' + f.id);
	const start = await startReturn(page);
	await start.getByRole('button', { name: 'Вернуть поставщику' }).click();
	await expect(start).toBeHidden();
	await expect(page.getByRole('button', { name: /Закрыть возврат/ })).toBeVisible();
	expect((await f.cash()).total).toBe(0);
	const saved = await f.stock();
	const updated = await request.patch('/api/v1/stock/' + f.id + '?version=' + saved.version, {
		data: { price: 900000 }
	});
	await expect(updated).toBeOK();
	await page.goto('/reports?tab=stock&p=' + f.point);
	const pending = page.getByRole('region', { name: 'Открытые возвраты' });
	await expect(page.getByRole('tab', { name: 'Склад', exact: true })).toBeInViewport({
		ratio: 0.99
	});
	await pending.getByRole('link', { name: f.name, exact: true }).click();
	const close = page.getByRole('button', { name: /Закрыть возврат №/ });
	await close.click();
	const dialog = page.getByRole('dialog', { name: 'Закрыть возврат', exact: true });
	await choose(page, 'Результат', 'Деньги получены');
	await expect(dialog).toContainText('1 500 ₽');
	await dialog.getByRole('textbox', { name: /Получено/ }).fill('1200');
	await expect(dialog).toContainText(/Потери\s*300\s₽/);
	await dialog.getByRole('button', { name: 'Закрыть возврат' }).click();
	await expect(dialog).toBeHidden();
	await expect(close).toHaveCount(0);
	expect((await f.stock()).quantity).toBe(2);
	expect((await f.cash()).totals.closing).toBe(120000);
	const again = await startReturn(page);
	await again.getByRole('button', { name: 'Вернуть поставщику' }).click();
	await close.click();
	await choose(page, 'Результат', 'Получена замена');
	await dialog.getByRole('button', { name: 'Закрыть возврат' }).click();
	await expect(dialog).toBeHidden();
	expect((await f.stock()).balances).toEqual([
		expect.objectContaining({ service_point_id: f.point, quantity: 2, unplaced: 2 })
	]);
	const report = await f.report();
	expect(report.totals).toEqual({
		purchases: 0,
		received: 1,
		removed: 2,
		refunds: 120000,
		losses: 30000
	});
	expect(report.open_returns).toEqual([]);
	expect((await f.cash()).total).toBe(1);
	await page.goto('/reports?tab=stock&p=' + f.point);
	await expect(page.getByRole('region', { name: 'Итоги склада' })).toContainText(/Потери\s*300\s₽/);
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
	await expect(pending).toHaveCount(0);
});

test('Повтор закупки после потери тела успешного ответа не удваивает оплату и остаток', async ({
	page,
	request
}) => {
	const f = await fixture(request);
	const keys: string[] = [];
	await page.route('**/api/v1/stock/' + f.id + '/operations', async (route) => {
		keys.push(route.request().postDataJSON().request_key);
		const response = await route.fetch();
		if (keys.length === 1) await route.fulfill({ response, json: {} });
		else await route.fulfill({ response });
	});
	await page.goto('/stock?item=' + f.id);
	await page
		.getByRole('button', { name: /Увеличить остаток/ })
		.first()
		.click();
	const form = page.getByRole('dialog', { name: 'Поступление', exact: true });
	await choose(page, 'Причина', 'Оплаченная закупка');
	await form.getByRole('textbox', { name: 'Количество' }).fill('2');
	await form.getByRole('radio', { name: 'Карта' }).click();
	await expect(form).toContainText(/Касса\s*−3\s000\s₽/);
	await form.getByRole('button', { name: 'Записать закупку' }).click();
	await form.getByRole('button', { name: 'Повторить', exact: true }).click({ timeout: 5000 });
	await expect(form).toBeHidden();
	expect(keys).toHaveLength(2);
	expect(keys[1]).toBe(keys[0]);
	expect((await f.stock()).quantity).toBe(5);
	expect((await f.cash()).items).toEqual([
		expect.objectContaining({ kind: 'expense', method: 'card', amount: -300000 })
	]);
	await page.reload();
	await page
		.getByRole('button', { name: /Уменьшить остаток/ })
		.first()
		.click();
	const minus = page.getByRole('dialog', { name: 'Списание', exact: true });
	await choose(page, 'Причина', 'Утеря');
	await minus.getByRole('button', { name: 'Списать', exact: true }).click();
	await expect(minus).toBeHidden();
	expect((await f.cash()).total).toBe(1);
	expect((await f.report()).totals).toEqual({
		received: 2,
		removed: 1,
		purchases: 300000,
		losses: 150000,
		refunds: 0
	});
});

test('При пустом количестве и превышении остатка клавиши не проводят возврат', async ({
	page,
	request
}) => {
	const f = await fixture(request);
	await page.goto('/stock?item=' + f.id);
	const form = await startReturn(page);
	await choose(page, 'Результат', 'Деньги получены');
	const qty = form.getByRole('textbox', { name: 'Количество' });
	const submit = form.getByRole('button', { name: 'Вернуть поставщику' });
	const mod = await page.evaluate(() =>
		/Mac|iPhone|iPad/.test(navigator.platform) ? 'Meta' : 'Control'
	);
	await qty.fill('2');
	for (const text of ['', '0', '8']) {
		await qty.fill(text);
		await qty.press(mod + '+Enter');
		await expect(submit).toBeDisabled();
		await qty.blur();
		await expect(qty).toHaveValue(text);
	}
	expect((await f.stock()).quantity).toBe(3);
	expect((await f.cash()).total).toBe(0);
	await qty.fill('2');
	await qty.press(mod + '+Enter');
	await expect(form).toBeHidden();
	expect((await f.stock()).quantity).toBe(1);
	expect((await f.cash()).totals.closing).toBe(300000);
});

test('У старого сервера работает пересчёт без новых запросов', async ({ page, request }) => {
	const f = await fixture(request);
	await page.route('**/api/v1/server-info', async (route) => {
		const response = await route.fetch();
		const body = await response.json();
		delete body.stock_operations;
		await route.fulfill({ response, json: body });
	});
	const calls: string[] = [];
	page.on('request', (req) => {
		if (/\/api\/v1\/(stock\/\d+\/(operations|returns)|reports\/stock)/.test(req.url()))
			calls.push(req.url());
	});
	await page.goto('/stock?item=' + f.id);
	await page
		.getByRole('button', { name: /Уменьшить остаток/ })
		.first()
		.click();
	const form = page.getByRole('dialog', { name: 'Списание', exact: true });
	await expect(form).toContainText('Обновите сервер');
	await form.getByRole('button', { name: 'Сохранить остаток' }).click();
	await expect(form).toBeHidden();
	expect((await f.stock()).quantity).toBe(2);
	await page.goto('/reports?tab=stock');
	await expect(page.getByText(/Для складского отчёта обновите сервер/)).toBeVisible();
	await expect(page.getByRole('tab', { name: 'Склад', exact: true })).toHaveCount(0);
	expect(calls).toEqual([]);
});
