import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import type { StockItem } from '$api/StockItem';
import type { StockPage } from '$api/StockPage';
import type { StockLoadPreview } from '$api/StockLoadPreview';
import type { StockOfferPage } from '$api/StockOfferPage';
import type { ServicePoint } from '$api/ServicePoint';
import {
	createOrder,
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	sessionToken,
	uniq
} from './support/api';

const stock = '/api/v1/stock';
const sheet = (page: Page) => page.getByRole('dialog', { name: 'Импорт наименований' });
const button = (page: Page, name: string | RegExp) =>
	sheet(page).getByRole('button', { name, exact: typeof name === 'string' });
const one = 'Импортировать 1 строку';
const price = (name: string, sku = '0001', value = '2380') =>
	'Товар\tКод\tЦена\n' + name + '\t' + sku + '\t' + value;
async function open(page: Page, text: string, supplier: string, warehouse = true) {
	await page.getByRole('button', { name: 'Импорт', exact: true }).click();
	const form = sheet(page);
	await form.getByRole('textbox', { name: 'Список наименований' }).fill(text);
	await form.getByRole('combobox', { name: 'Поставщик' }).fill(supplier);
	if (warehouse) await form.getByRole('checkbox', { name: 'На склад', exact: true }).check();
	await button(page, 'Проверить строки').click();
	await expect(button(page, /Импортировать/)).toBeVisible();
}
async function records(request: APIRequestContext, query: string) {
	const reply = await request.post(stock + '/catalog/search', {
		data: { query, limit: 20, offset: 0 }
	});
	await expect(reply).toBeOK();
	const found: StockOfferPage = await reply.json();
	return found.items;
}
async function items(request: APIRequestContext, query: string) {
	const reply = await request.get(stock, { params: { query, as_text: true } });
	await expect(reply).toBeOK();
	const found: StockPage = await reply.json();
	return found.items;
}
async function point(request: APIRequestContext) {
	const reply = await request.post('/api/v1/service-points', { data: { name: uniq('Точка') } });
	await expect(reply).toBeOK();
	return (await reply.json()) as ServicePoint;
}
test('Ответ потерян после записи, два прайса ведут к одному артикулу. Приход через плюс и стоимость в заказе', async ({
	page,
	request
}) => {
	const name = uniq('Модуль');
	const branch = await point(request);
	const bodies: string[] = [];
	await page.route('**/api/v1/stock/load/apply', async (route) => {
		bodies.push(route.request().postData()!);
		const response = await route.fetch();
		await expect(response).toBeOK();
		if (bodies.length === 1) await route.fulfill({ response, json: {} });
		else await route.fulfill({ response });
	});
	await page.goto('/stock?point=' + branch.id);
	await open(page, price(name), uniq('Первый'));
	await button(page, one).click();
	await button(page, /Повторить/).click();
	await expect(button(page, 'Готово')).toBeVisible();
	expect(bodies).toHaveLength(2);
	expect(bodies[1]).toBe(bodies[0]);
	const original = await items(request, name);
	expect(original).toHaveLength(1);
	const item = original[0]!;
	expect(item).toMatchObject({
		quantity: 0,
		price: 0,
		restock_threshold: 0,
		balances: [expect.objectContaining({ service_point_id: branch.id, quantity: 0 })]
	});
	const cash = async () => {
		const res = await request.get('/api/v1/cash?point_id=' + branch.id);
		await expect(res).toBeOK();
		return await res.json();
	};
	expect((await cash()).total).toBe(0);
	await button(page, 'Готово').click();
	await open(page, price(name, 'A-07', '2250'), uniq('Второй'));
	await button(page, /^Строка 2,/).click();
	await button(page, 'Связать с арт. ' + item.id).click();
	await button(page, 'Проверить снова').click();
	await button(page, one).click();
	await button(page, 'Готово').click();
	const offers = await records(request, name);
	expect(offers).toHaveLength(2);
	expect(offers.map((row) => row.price).sort()).toEqual([225000, 238000]);
	for (const offer of offers) expect(offer.link).toMatchObject({ kind: 'live', id: item.id });
	expect(await items(request, name)).toEqual(original);
	await page.goto('/stock?point=' + branch.id + '&item=' + item.id);
	await page
		.getByRole('button', { name: /Увеличить остаток/ })
		.first()
		.click();
	const receipt = page.getByRole('dialog', { name: 'Поступление', exact: true });
	await receipt.getByRole('combobox', { name: 'Причина' }).click();
	await page.getByRole('option', { name: 'Оплаченная закупка' }).click();
	await receipt.getByRole('textbox', { name: 'Количество' }).fill('2');
	await receipt.getByRole('textbox', { name: 'Цена за штуку' }).fill('2200');
	await receipt.getByRole('button', { name: 'Записать закупку' }).click();
	await expect(receipt).toBeHidden();
	expect((await items(request, name))[0]).toMatchObject({ quantity: 2, price: 0 });
	expect((await cash()).items).toEqual([
		expect.objectContaining({ kind: 'expense', amount: -440000 })
	]);
	const order = await createOrder(request, { service_point_id: branch.id });
	const parts = await request.post('/api/v1/orders/' + order.id + '/parts', {
		data: {
			stock_item_id: item.id,
			service_point_id: branch.id,
			quantity: 1,
			request_key: uniq('part')
		}
	});
	await expect(parts).toBeOK();
	expect((await parts.json()).parts).toEqual([
		expect.objectContaining({ price: 0, stock_item_id: item.id })
	]);
});
test('Справочник сохраняет поиск, повтор строки и исправленная цена отражаются в итоге, тот же файл не меняет данные', async ({
	page,
	request
}) => {
	const name = uniq('Стекло'),
		supplier = uniq('Линия');
	await page.goto('/stock?q=' + encodeURIComponent(name));
	await page.getByRole('button', { name: 'Справочник', exact: true }).click();
	const catalog = page.getByRole('dialog', { name: 'Справочник наименований' });
	const query = catalog.getByRole('searchbox', { name: /Поиск/ });
	await query.fill(name);
	const text = price(name) + '\n' + name + '\t0001\t2380\n' + name + ' с рамкой\t0002\t1,005';
	await catalog.getByRole('button', { name: 'Импорт', exact: true }).click();
	await sheet(page).getByRole('textbox', { name: 'Список наименований' }).fill(text);
	await sheet(page).getByRole('combobox', { name: 'Поставщик' }).fill(supplier);
	await button(page, 'Проверить строки').click();
	await button(page, /^Строка 4,/).click();
	await button(page, 'Исправить строку').click();
	const fix = page.getByRole('dialog', { name: 'Строка 4', exact: true });
	await fix.getByRole('checkbox', { name: 'Заменить цену' }).check();
	await fix.getByRole('textbox', { name: 'Цена' }).fill('2300');
	await fix.getByRole('button', { name: 'Применить исправления' }).click();
	await button(page, 'Проверить снова').click();
	await button(page, 'Импортировать 2 строки').click();
	await expect(sheet(page)).toContainText(/Повтор строки 2/);
	await button(page, 'Готово').click();
	await expect(query).toHaveValue(name);
	await expect(catalog.getByRole('article')).toHaveCount(2);
	const original = await records(request, name);
	expect(original.map((o) => o.price).sort()).toEqual([230000, 238000]);
	await catalog.getByRole('button', { name: 'Закрыть', exact: true }).click();
	await expect(page.getByRole('searchbox', { name: 'Фильтр списка' })).toHaveValue(name);
	await open(page, text.replace('1,005', '2300'), supplier, false);
	await expect(button(page, 'Импортировать 0 строк')).toBeDisabled();
	await expect(sheet(page)).toContainText('Без изменений');
	expect(await records(request, name)).toEqual(original);
	expect(await items(request, name)).toHaveLength(0);
});
test('На телефоне только склад, внешний код не сохраняется, «Все точки» открывает нулевой остаток', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await page.addInitScript(() =>
		localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
	);
	const name = uniq('Шлейф');
	await page.goto('/stock?point=none');
	await page.getByRole('button', { name: 'Ещё действия склада' }).click();
	await page.getByRole('menuitem', { name: 'Импорт' }).click();
	const form = sheet(page);
	await form.getByRole('checkbox', { name: 'На склад', exact: true }).check();
	await form.getByRole('checkbox', { name: 'В справочник', exact: true }).uncheck();
	await form.getByRole('textbox', { name: 'Список наименований' }).fill(price(name));
	await button(page, 'Проверить строки').click();
	await button(page, one).click();
	await expect(button(page, /Открыть позицию/)).toBeVisible();
	expect(await records(request, name)).toHaveLength(0);
	expect(await items(request, name)).toEqual([
		expect.objectContaining({ name, quantity: 0, price: 238000 })
	]);
	await button(page, 'Все точки').click();
	await expect(page).not.toHaveURL(/point=none/);
	await expect(page.getByText(name, { exact: true }).first()).toBeVisible();
});
test('Предупреждение о старом складе разрешает добавить только предложения', async ({
	page,
	request
}) => {
	const name = uniq('Разъём');
	// Публичный API создаёт только новые переносы со складом. Имитируем один признак старой базы.
	await page.route('**/api/v1/stock/load/preview', async (route) => {
		const response = await route.fetch();
		const json: StockLoadPreview = await response.json();
		if (json.summary.create_items) json.pending_import_id = 37;
		await route.fulfill({ response, json });
	});
	await page.goto('/stock');
	await open(page, price(name), uniq('Резерв'));
	await expect(button(page, one)).toBeDisabled();
	await expect(sheet(page)).toContainText('перенести старый склад отдельно уже нельзя');
	await button(page, 'Только в справочник').click();
	await button(page, one).click();
	await button(page, 'Готово').click();
	expect(await items(request, name)).toHaveLength(0);
	expect((await records(request, name))[0]?.link.kind).toBe('free');
});
test('Архивирование точки до подтверждения откатывает обе строки, новая проверка требует выбора точки', async ({
	page,
	request
}) => {
	const name = uniq('Диод'),
		branch = await point(request);
	await page.goto('/stock?point=' + branch.id);
	await open(page, name + ' 1\n' + name + ' 2', uniq('Филиал'));
	const archived = await request.patch('/api/v1/service-points/' + branch.id, {
		data: { archived: true }
	});
	await expect(archived).toBeOK();
	await button(page, 'Импортировать 2 строки').click();
	await expect(button(page, /Проверить оставшиеся/)).toBeVisible();
	expect(await items(request, name)).toHaveLength(0);
	expect(await records(request, name)).toHaveLength(0);
	await button(page, /Проверить оставшиеся/).click();
	const choice = sheet(page).getByRole('combobox', { name: 'Точка', exact: true });
	await expect(choice).toHaveAttribute('aria-invalid', 'true');
	await expect(button(page, 'Проверить строки')).toBeDisabled();
	await choice.click();
	await page.getByRole('option', { name: 'Без точки', exact: true }).click();
	await button(page, 'Проверить строки').click();
	await expect(button(page, 'Импортировать 2 строки')).toBeEnabled();
	expect(await items(request, name)).toHaveLength(0);
});
test.describe('Сеансы склада', () => {
	const origin = 'http://127.0.0.1:4174';
	test.use({ baseURL: origin });
	async function login(page: Page, user: string, password: string) {
		await page.goto('/login');
		await page.getByLabel('Логин').fill(user);
		await page.getByLabel('Пароль').fill(password);
		await page.getByRole('button', { name: 'Войти' }).click();
		await expect(page).toHaveURL(/\/orders/);
	}
	test('Привязка с другого рабочего места сохраняет историю, спорная партия сотрудника не создаёт лишнее', async ({
		page,
		browser
	}) => {
		await login(page, E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD);
		const headers = { Authorization: 'Bearer ' + (await sessionToken(page)) };
		const role = await page.request.post('/api/v1/roles', {
			headers,
			data: { name: uniq('Приёмка'), permissions: ['stock_view', 'stock_create', 'stock_edit'] }
		});
		await expect(role).toBeOK();
		const user = uniq('load'),
			password = 'test-load-only';
		const account = await page.request.post('/api/v1/users', {
			headers,
			data: {
				login: user,
				password,
				display_name: user,
				role_id: (await role.json()).id,
				can_sign_in: true,
				is_master: false
			}
		});
		await expect(account).toBeOK();
		const name = uniq('Корпус'),
			supplier = uniq('Фирма'),
			target = uniq('Деталь');
		const created = await page.request.post(stock, {
			headers,
			data: { name: target, price: 320000, quantity: 2 }
		});
		await expect(created).toBeOK();
		const existing: StockItem = await created.json();
		await page.goto('/stock');
		await open(page, price(name), supplier, false);
		await button(page, one).click();
		await button(page, 'Готово').click();
		const find = async () => {
			const found = await page.request.post(stock + '/catalog/search', {
				headers,
				data: { query: name, offset: 0, limit: 100 }
			});
			await expect(found).toBeOK();
			return ((await found.json()) as StockOfferPage).items;
		};
		const offer = (await find())[0]!;
		const employee = await browser.newPage({
			baseURL: origin,
			viewport: { width: 1366, height: 768 }
		});
		try {
			await login(employee, user, password);
			await employee.goto('/stock');
			await open(employee, price(name) + '\n' + name + ' запасной\t0002\t2400', supplier);
			await expect(button(employee, 'Импортировать 2 строки')).toBeEnabled();
			await page.goto('/stock?item=' + existing.id);
			const panel = page.getByRole('dialog', { name: target, exact: true });
			await panel.getByRole('button', { name: 'Поставщики' }).click();
			await expect(panel.getByText('Нет предложений')).toBeVisible();
			const linked = await employee.request.put(stock + '/catalog/' + offer.id + '/link', {
				headers: { Authorization: 'Bearer ' + (await sessionToken(employee)) },
				data: { version: offer.version, target: { id: existing.id, version: existing.version } }
			});
			await expect(linked).toBeOK();
			await expect(panel.getByText(name, { exact: true })).toBeVisible();
			await expect(
				panel.getByText('Привязано предложение №' + offer.id + ' «' + name + '»', { exact: true })
			).toBeVisible();
			await button(employee, 'Импортировать 2 строки').click();
			await button(employee, /Проверить оставшиеся/).click();
			await expect(button(employee, one)).toBeEnabled();
			expect(await find()).toEqual([
				expect.objectContaining({
					id: offer.id,
					link: expect.objectContaining({ id: existing.id })
				})
			]);
			const list = await page.request.get(stock, { headers, params: { query: name } });
			await expect(list).toBeOK();
			expect((await list.json()).total).toBe(0);
		} finally {
			await employee.close();
		}
	});
});
