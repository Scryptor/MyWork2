import {
	expect,
	request as playwrightRequest,
	test,
	type APIRequestContext,
	type Browser,
	type Page
} from '@playwright/test';
import type { ServicePoint } from '$api/ServicePoint';
import type { StockItem } from '$api/StockItem';
import {
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD,
	createOrder,
	fetchOrder,
	patchOrder,
	sessionToken,
	uniq
} from './support/api';

// «Запчасти» of an order on the server with an administrator (4174): written off from the stock in the panel
// and given back, the last unit taken meanwhile, the full card, a user who may edit orders but not see the
// stock. Names are unique: the server is shared.

const ORIGIN = 'http://127.0.0.1:4174';
test.use({
	baseURL: ORIGIN,
	screen: { width: 1280, height: 720 },
	viewport: { width: 1280, height: 720 }
});

const USER_PASSWORD = 'e2e-parts-password';

async function signInAdmin(page: Page) {
	await page.goto('/login');
	await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page).toHaveURL(/\/orders/);
}

/** An API context that acts as the signed-in administrator of the page. */
async function api(page: Page): Promise<APIRequestContext> {
	return playwrightRequest.newContext({
		baseURL: ORIGIN,
		extraHTTPHeaders: { Authorization: `Bearer ${(await sessionToken(page)) ?? ''}` }
	});
}

async function makeItem(request: APIRequestContext, name: string, quantity: number) {
	const made = await request.post('/api/v1/stock', {
		data: {
			name,
			device_type: '',
			part_type: '',
			brand: '',
			model: '',
			color: '',
			note: '',
			quantity,
			price: 100_000,
			restock_threshold: 0
		}
	});
	expect(made.ok(), await made.text()).toBe(true);
	return (await made.json()) as { id: number };
}

async function itemQuantity(request: APIRequestContext, id: number): Promise<number> {
	const row = await request.get(`/api/v1/stock/${id}`);
	return ((await row.json()) as { quantity: number }).quantity;
}

async function writeOff(request: APIRequestContext, orderId: number, itemId: number, n: number) {
	const made = await request.post(`/api/v1/orders/${orderId}/parts`, {
		data: { stock_item_id: itemId, quantity: n, request_key: uniq('k') }
	});
	expect(made.ok(), await made.text()).toBe(true);
}

/** The order panel of an order found by its unique model. */
async function openPanel(page: Page, model: string, id: number) {
	await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=all`);
	await page.getByRole('gridcell', { name: String(id), exact: true }).click();
	const panel = page.getByRole('dialog', { name: new RegExp(`^№ ${id}(?!\\d)`) });
	await expect(panel.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	return panel;
}

test('запчасть клиента переходит из ожидания в получение и попадает в гарантию', async ({
	page
}) => {
	await signInAdmin(page);
	const request = await api(page);
	try {
		const model = uniq('Модель');
		const order = await createOrder(request, { model, warranty: '30 дней', need_parts: true });
		const panel = await openPanel(page, model, order.id);
		const block = panel.getByRole('region', { name: 'Запчасти', exact: true });
		await block.getByRole('button', { name: 'Запчасти', expanded: false }).click();
		await block.getByRole('radio', { name: 'Клиент сам заказал' }).check();
		const picker = block.getByRole('combobox', { name: 'Запчасть клиента' });
		await expect(picker).toContainText('Без уточнения');
		await picker.click();
		await page.getByRole('option', { name: 'Дисплей', exact: true }).click();
		const current = () => fetchOrder(request, order.id);
		await expect
			.poll(async () => (await current()).client_part_info)
			.toEqual({ name: 'Дисплей', pending: true });
		const clause = 'На эту запчасть гарантия сервисного центра не распространяется.';
		await expect(panel).not.toContainText(clause);
		await expect(block).not.toContainText('Запчастей пока нет');
		await block.getByRole('button', { name: 'Запчасти', expanded: true }).click();
		await expect(block.getByRole('button', { name: 'Запчасти' })).toContainText('Дисплей');

		await page.goto(`/orders/${order.id}`);
		const main = page.getByRole('main');
		const parts = main.getByRole('region', { name: 'Запчасти', exact: true });
		await expect(parts.getByRole('radio', { name: 'Клиент сам заказал' })).toBeChecked();
		await parts.getByRole('radio', { name: 'Клиент уже принёс' }).check();
		await expect(main).toContainText(clause);
		await expect.poll(async () => (await current()).client_part).toBe('Дисплей');
		expect(await current()).toMatchObject({
			need_parts: true,
			status_id: order.status_id,
			warranty: '30 дней',
			warranty_term: { value: 30, unit: 'days' },
			extra_costs: 0
		});
		await main.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${order.id}` });
		await expect(issue).toContainText(clause);
		await expect(issue).toContainText('Дисплей');
		await expect(issue.getByRole('combobox', { name: 'Гарантия' })).toHaveValue('30 дней');
		await page.keyboard.press('Escape');
		await expect(issue).toBeHidden();
		await page.setViewportSize({ width: 390, height: 844 });
		await parts.getByRole('radio', { name: 'Нет', exact: true }).check();
		await expect.poll(async () => (await current()).client_part_info).toBeNull();
		await expect(main).not.toContainText(clause);
		await expect(parts.getByRole('combobox', { name: 'Запчасть клиента' })).toHaveCount(0);
	} finally {
		await request.dispose();
	}
});

test('на узком экране варианты остаются рядом, длинный артикул помещается в пояснение', async ({
	page
}) => {
	await signInAdmin(page);
	const request = await api(page);
	try {
		const name = uniq('Экран') + 'X'.repeat(65);
		const order = await createOrder(request, { client_part: name });
		await page.setViewportSize({ width: 320, height: 720 });
		await page.goto(`/orders/${order.id}`);
		const main = page.getByRole('main');
		const group = main.getByRole('radiogroup', { name: 'Запчасть клиента' });
		const options = group.getByRole('radio');
		await expect(options).toHaveCount(3);
		const rows = await options.evaluateAll((items) =>
			items.map((el) => Math.round(el.getBoundingClientRect().top))
		);
		expect(new Set(rows).size).toBe(1);
		const note = main.getByRole('status').filter({ hasText: name });
		await expect(note).toBeVisible();
		expect(await note.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	} finally {
		await request.dispose();
	}
});

test('a part is written off and given back', async ({ page }) => {
	const id = uniq('p');
	await signInAdmin(page);
	const request = await api(page);
	const model = uniq('Модель');
	const item = await makeItem(request, `P-${id}`, 2);
	const order = await createOrder(request, { model });
	await patchOrder(request, order.id, { extra_costs: 50_000 });

	const panel = await openPanel(page, model, order.id);
	const block = panel.getByRole('region', { name: 'Запчасти', exact: true });
	await block.getByRole('button', { name: 'Запчасти', expanded: false }).click();
	await block.getByRole('button', { name: 'Добавить со склада' }).click();
	const dialog = page.getByRole('dialog', { name: 'Запчасть со склада' });
	await dialog.getByRole('searchbox', { name: 'Поиск по складу' }).fill(`p-${id}`);
	await dialog.getByRole('button', { name: new RegExp(`P-${id} 2 шт\\.`) }).click();
	await dialog.getByRole('textbox', { name: 'Количество' }).fill('2');
	await dialog.getByRole('button', { name: 'Списать', exact: true }).click();
	await expect(dialog).toBeHidden();

	await expect(block.getByRole('listitem')).toContainText(new RegExp(`P-${id} × 2 — 2\\s000\\s₽`));
	await expect(block).toContainText(/Итого\s+2\s000\s₽/);
	await expect(panel).toContainText(/Себестоимость\s+2\s500\s₽/);
	expect(await itemQuantity(request, item.id)).toBe(0);
	// The version of the order stays, yet the journal shows the write-off at once.
	await expect(panel).toContainText(`Списано со склада: P-${id} × 2`);

	await block.getByRole('button', { name: 'Вернуть на склад' }).click();
	const confirm = page.getByRole('alertdialog', { name: 'Вернуть на склад?' });
	await expect(confirm).toContainText(`Вернуть «P-${id}» × 2 на склад?`);
	await confirm.getByRole('button', { name: 'Вернуть', exact: true }).click();
	await expect(block.getByRole('listitem')).toHaveCount(0);
	await expect(panel).not.toContainText('Себестоимость');
	expect(await itemQuantity(request, item.id)).toBe(2);
	await expect(panel).toContainText(`Возвращено на склад: P-${id}`);
	await request.dispose();
});

test('запчасть без ячейки из другой точки списывают явно и возвращают в ту же точку', async ({
	page
}) => {
	await signInAdmin(page);
	const request = await api(page);
	const point = async (name: string): Promise<ServicePoint> => {
		const result = await request.post('/api/v1/service-points', { data: { name: uniq(name) } });
		expect(result.ok(), await result.text()).toBe(true);
		return result.json();
	};
	const local = await point('Центр');
	const remote = await point('Север');
	const model = uniq('Заказ');
	const order = await createOrder(request, { model, service_point_id: local.id });
	const made = await request.post('/api/v1/stock', {
		data: { name: uniq('Шлейф'), service_point_id: remote.id, quantity: 2 }
	});
	expect(made.ok(), await made.text()).toBe(true);
	const item: StockItem = await made.json();
	const panel = await openPanel(page, model, order.id);
	const block = panel.getByRole('region', { name: 'Запчасти', exact: true });
	await block.getByRole('button', { name: 'Запчасти', expanded: false }).click();
	await block.getByRole('button', { name: 'Добавить со склада' }).click();
	const dialog = page.getByRole('dialog', { name: 'Запчасть со склада' });
	await dialog.getByRole('searchbox', { name: 'Поиск по складу' }).fill(item.name);
	await dialog.getByRole('button', { name: new RegExp(item.name) }).click();
	const source = dialog.getByRole('combobox', { name: 'Откуда списать' });
	await expect(source).toContainText(local.name);
	const send = dialog.getByRole('button', { name: 'Списать', exact: true });
	await expect(send).toBeDisabled();
	await source.click();
	await page.getByRole('option', { name: new RegExp(remote.name) }).click();
	await send.click();
	await expect(block.getByRole('listitem')).toContainText(remote.name);
	expect(await itemQuantity(request, item.id)).toBe(1);
	await block.getByRole('button', { name: /Вернуть на склад/ }).click();
	const confirm = page.getByRole('alertdialog', { name: 'Вернуть на склад?' });
	await expect(confirm).toContainText(remote.name);
	await confirm.getByRole('button', { name: 'Вернуть', exact: true }).click();
	await expect(block.getByRole('listitem')).toHaveCount(0);
	const restored: StockItem = await (await request.get(`/api/v1/stock/${item.id}`)).json();
	expect(restored.balances).toMatchObject([
		{ service_point_id: remote.id, quantity: 2, unplaced: 2 }
	]);
	await request.dispose();
});

test('the last unit taken meanwhile is refused with the stock shown', async ({ page }) => {
	const id = uniq('l');
	await signInAdmin(page);
	const request = await api(page);
	const model = uniq('Модель');
	const item = await makeItem(request, `L-${id}`, 1);
	const order = await createOrder(request, { model });
	const other = await createOrder(request);

	const panel = await openPanel(page, model, order.id);
	await panel.getByRole('button', { name: 'Запчасти', expanded: false }).click();
	await panel.getByRole('button', { name: 'Добавить со склада' }).click();
	const dialog = page.getByRole('dialog', { name: 'Запчасть со склада' });
	await dialog.getByRole('searchbox', { name: 'Поиск по складу' }).fill(`l-${id}`);
	const row = dialog.getByRole('button', { name: new RegExp(`L-${id}`) });
	await expect(row).toContainText('1 шт.');
	await row.click();

	await writeOff(request, other.id, item.id, 1);
	await dialog.getByRole('button', { name: 'Списать', exact: true }).click();
	await expect(dialog).toContainText('На складе не хватает: осталось 0');
	await expect(dialog.getByRole('button', { name: new RegExp(`L-${id}`) })).toContainText('0 шт.');
	expect(await itemQuantity(request, item.id)).toBe(0);
	await expect(panel.getByRole('region', { name: 'Запчасти', exact: true })).not.toContainText(
		`L-${id}`
	);
	await request.dispose();
});

test('the full card shows «Запчасти»', async ({ page }) => {
	const id = uniq('c');
	await signInAdmin(page);
	const request = await api(page);
	const item = await makeItem(request, `C-${id}`, 3);
	const order = await createOrder(request);
	await writeOff(request, order.id, item.id, 2);

	await page.goto(`/orders/${order.id}`);
	const block = page.getByRole('main').getByRole('region', { name: 'Запчасти', exact: true });
	await expect(block.getByRole('listitem')).toContainText(new RegExp(`C-${id} × 2 — 2\\s000\\s₽`));
	await expect(block).toContainText(/Итого\s+2\s000\s₽/);
	await expect(block.getByRole('link', { name: `C-${id}` })).toHaveAttribute(
		'href',
		new RegExp(`/stock\\?item=${item.id}$`)
	);
	await request.dispose();
});

test('narrow, «Запчасти» are in the main tab without switching', async ({ page }) => {
	const id = uniq('n');
	await signInAdmin(page);
	const request = await api(page);
	const item = await makeItem(request, `N-${id}`, 3);
	const order = await createOrder(request);
	await writeOff(request, order.id, item.id, 1);

	await page.setViewportSize({ width: 800, height: 900 });
	await page.goto(`/orders/${order.id}`);
	const block = page.getByRole('main').getByRole('region', { name: 'Запчасти', exact: true });
	await expect(block.getByRole('listitem')).toContainText(new RegExp(`N-${id} × 1`));
	await expect(page.getByRole('tab', { name: 'Заказ' })).toHaveAttribute('aria-selected', 'true');
	await request.dispose();
});

test('an unsaved edit of the card is saved without a dispute after a write-off, and the journal shows it', async ({
	page
}) => {
	const id = uniq('f');
	await signInAdmin(page);
	const request = await api(page);
	const item = await makeItem(request, `F-${id}`, 3);
	const order = await createOrder(request);

	await page.goto(`/orders/${order.id}`);
	const main = page.getByRole('main');
	const note = `Заметка ${id}`;
	// Держим сам запрос правки до завершения списания. Задержка автосохранения здесь не важна.
	let resume!: () => void;
	const held = new Promise<void>((resolve) => (resume = resolve));
	let pending = false;
	await page.route(
		(url) => url.pathname === `/api/v1/orders/${order.id}`,
		async (route) => {
			if (route.request().method() === 'PATCH') {
				pending = true;
				await held;
			}
			await route.continue();
		}
	);
	await main.getByRole('textbox', { name: 'Неисправность' }).fill(note);
	try {
		await expect.poll(() => pending).toBe(true);
		const block = main.getByRole('region', { name: 'Запчасти', exact: true });
		await block.getByRole('button', { name: 'Добавить со склада' }).click();
		const dialog = page.getByRole('dialog', { name: 'Запчасть со склада' });
		await dialog.getByRole('searchbox', { name: 'Поиск по складу' }).fill(`f-${id}`);
		await dialog.getByRole('button', { name: new RegExp(`F-${id} 3 шт\\.`) }).click();
		await dialog.getByRole('button', { name: 'Списать', exact: true }).click();
		await expect(dialog).toBeHidden();

		await expect(block.getByRole('listitem')).toHaveCount(1);
		expect(await itemQuantity(request, item.id)).toBe(2);
		expect((await fetchOrder(request, order.id)).malfunction).not.toBe(note);
		await expect(main.getByRole('textbox', { name: 'Неисправность' })).toHaveValue(note);
	} finally {
		resume();
	}
	await expect(main.getByText('✓ Сохранено')).toBeVisible();
	expect((await fetchOrder(request, order.id)).malfunction).toBe(note);
	await expect(main.getByText('изменили на другом компьютере')).toHaveCount(0);
	await expect(main.getByRole('region', { name: 'История изменений' })).toContainText(
		`Списано со склада: F-${id} × 1`
	);
	await page.reload();
	await expect(main.getByRole('textbox', { name: 'Неисправность' })).toHaveValue(note);
	await request.dispose();
});

async function signInAs(browser: Browser, login: string) {
	const context = await browser.newContext({ baseURL: ORIGIN });
	const page = await context.newPage();
	await page.goto('/login');
	await page.getByLabel('Логин').fill(login);
	await page.getByLabel('Пароль').fill(USER_PASSWORD);
	await page.getByRole('button', { name: 'Войти' }).click();
	await expect(page).toHaveURL(/\/orders/);
	return { page, context };
}

test('без просмотра склада можно отметить запчасть клиента, складские строки остаются только для чтения', async ({
	page,
	browser
}) => {
	const id = uniq('r');
	await signInAdmin(page);
	const request = await api(page);
	const item = await makeItem(request, `R-${id}`, 3);
	const order = await createOrder(request, { model: id });
	const role = await request.post('/api/v1/roles', {
		data: { name: uniq('Роль'), permissions: ['orders_create', 'orders_edit'] }
	});
	expect(role.ok(), await role.text()).toBe(true);
	const login = uniq('user');
	const made = await request.post('/api/v1/users', {
		data: {
			display_name: login,
			login,
			password: USER_PASSWORD,
			role_id: ((await role.json()) as { id: number }).id,
			can_sign_in: true,
			is_master: false
		}
	});
	expect(made.ok(), await made.text()).toBe(true);

	const user = await signInAs(browser, login);
	try {
		// В ссылке администратора остались закрытые колонки, сортировка и отбор из отчёта.
		await user.page.goto(
			`/orders?q=${id}&columns=id,extra_costs,parts_cost,costs,profit,master_pay,storage&sort=profit&zero_expenses=1&handoff_person=open&handoff_side=issue`
		);
		await expect(
			user.page.getByText(
				'Нет доступа к отчёту «Приём и выдача». Заказы показаны без фильтра из отчёта.'
			)
		).toBeVisible();
		await expect(user.page.getByRole('link', { name: '← К отчёту' })).toHaveCount(0);
		await expect(user.page.getByRole('list', { name: 'Выбранные фильтры' })).toContainText(
			/Расходы сервиса 0\s*₽/
		);
		const grid = user.page.getByRole('grid', { name: 'Заказы' });
		const row = grid
			.getByRole('row')
			.filter({ has: user.page.getByRole('gridcell', { name: String(order.id), exact: true }) });
		await expect(row.getByRole('gridcell', { name: /^0\s*₽$/ })).toHaveCount(3);
		await expect(
			grid.getByRole('columnheader', { name: /Прибыль|Начислено мастеру|Место устройства/ })
		).toHaveCount(0);
		await grid.getByRole('button', { name: 'Колонки' }).click();
		await expect(
			user.page.getByRole('checkbox', { name: 'Адрес клиента', exact: true })
		).toBeVisible();
		await expect(
			user.page.getByRole('checkbox', { name: /Прибыль|Начислено мастеру|Место устройства/ })
		).toHaveCount(0);
		await user.page.keyboard.press('Escape');
		// У пользователя нет просмотра склада. Списание у администратора всё равно меняет сумму в открытом списке.
		await writeOff(request, order.id, item.id, 1);
		await expect(row.getByRole('gridcell', { name: /^1\s*000\s*₽$/ })).toHaveCount(2);
		await expect(row.getByRole('gridcell', { name: /^0\s*₽$/ })).toHaveCount(1);
		await user.page.goto(`/orders/${order.id}`);
		const block = user.page
			.getByRole('main')
			.getByRole('region', { name: 'Запчасти', exact: true });
		await expect(block.getByRole('listitem')).toContainText(new RegExp(`R-${id} × 1`));
		await expect(block.getByRole('button', { name: 'Добавить со склада' })).toHaveCount(0);
		await expect(block.getByRole('button', { name: 'Вернуть на склад' })).toHaveCount(0);
		await expect(block.getByRole('link')).toHaveCount(0);
		await block.getByRole('radio', { name: 'Клиент уже принёс' }).check();
		await expect.poll(async () => (await fetchOrder(request, order.id)).client_part).toBe('');
		await expect(block).toContainText(/Итого\s+1\s000\s₽/);
		await expect(user.page.getByRole('main')).toContainText(
			'На эту запчасть гарантия сервисного центра не распространяется.'
		);
		expect(await itemQuantity(request, item.id)).toBe(2);
	} finally {
		await user.context.close();
		await request.dispose();
	}
});

test('при готовности заказа видны списанные детали и доступен подбор со склада', async ({
	page
}) => {
	await signInAdmin(page);
	const request = await api(page);
	const model = uniq('Модель');
	const item = await makeItem(request, uniq('Деталь'), 2);
	const order = await createOrder(request, { model });
	await writeOff(request, order.id, item.id, 1);
	const panel = await openPanel(page, model, order.id);
	await panel.getByRole('radio', { name: 'Готов' }).check();
	const prompt = panel.getByRole('region', { name: 'Проверьте запчасти' });
	await expect(prompt.getByRole('listitem')).toContainText('× 1');
	await prompt.getByRole('button', { name: 'Добавить со склада' }).click();
	await expect(page.getByRole('dialog', { name: 'Запчасть со склада' })).toBeVisible();
	expect(await itemQuantity(request, item.id)).toBe(1);
	await request.dispose();
});
