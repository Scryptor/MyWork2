import { test, expect, type Page } from '@playwright/test';
import type { Role } from '$api/Role';
import {
	createClient,
	createOrder,
	fetchOrder,
	patchClient,
	patchOrder,
	uniq,
	uniqPhone,
	E2E_ADMIN_LOGIN,
	E2E_ADMIN_PASSWORD
} from './support/api';
import { captureClipboard, copied } from './support/clipboard';
import { orderPanel, signIn } from './support/ui';

function command(page: Page, name: string) {
	return page.getByRole('menuitem', { name, exact: true });
}
test.beforeEach(async ({ page }) => captureClipboard(page));

test('готовый текст относится к строке под курсором и оставляет отмеченные заказы', async ({
	page,
	request
}) => {
	const model = uniq('CM');
	const a = await createOrder(request, { model });
	const b = await createOrder(request, { model });
	const c = await createOrder(request, {
		model,
		device_type: 'Планшет',
		brand: 'Маяк',
		device_condition: 'Скол на рамке',
		malfunction: 'Не вмикається\nПроверить разъём',
		device_password: 'условный ключ',
		internal_comment: 'для мастерской'
	});
	await patchOrder(request, c.id, { work_done: 'Восстановлен контакт', final_price: 92000 });
	await page.goto('/orders?q=' + model);
	const grid = page.getByRole('grid', { name: 'Заказы' });
	const row = (id: number) =>
		grid
			.getByRole('row')
			.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });
	for (const r of [a, b]) await row(r.id).getByRole('checkbox').click();
	await row(c.id).getByRole('gridcell').filter({ hasText: model }).click({ button: 'right' });
	await command(page, 'Скопировать для клиента').click();
	await expect.poll(() => copied(page)).toContain('Восстановлен контакт');
	const text = await copied(page);
	expect(text).toContain('Заказ № ' + c.id + '\nПланшет\nДата приёма — ');
	expect(text).toContain(
		'Примечания приёмки — Скол на рамке\nМаяк ' +
			model +
			'\nНеисправность со слов клиента — «Не вмикається\nПроверить разъём»'
	);
	expect(text).not.toMatch(/условный ключ|для мастерской/);
	for (const r of [a, b]) await expect(row(r.id).getByRole('checkbox')).toBeChecked();
	await expect(row(c.id).getByRole('checkbox')).not.toBeChecked();
	await expect(orderPanel(page, c.id)).toHaveCount(0);

	// Вызов команды записи тоже затрагивает только строку под курсором.
	await row(c.id).getByRole('gridcell').filter({ hasText: model }).click({ button: 'right' });
	await command(page, 'Отметки').focus();
	await page.keyboard.press('ArrowRight');
	const saved = page.waitForResponse(
		(r) =>
			r.request().method() === 'PATCH' && new URL(r.url()).pathname === '/api/v1/orders/' + c.id
	);
	await command(page, 'Позвонить').click();
	expect((await saved).ok()).toBe(true);
	expect((await fetchOrder(request, c.id)).need_call).toBe(true);
	for (const r of [a, b]) {
		expect((await fetchOrder(request, r.id)).version).toBe(r.version);
		await expect(row(r.id).getByRole('checkbox')).toBeChecked();
	}
});

test('выбор второго телефона из заказа запрашивает номера только по команде', async ({
	page,
	request
}) => {
	const model = uniq('Phone');
	const order = await createOrder(request, { model });
	const second = uniqPhone();
	await patchClient(request, order.client_id, {
		phones: [
			{ phone: uniqPhone(), note: 'Основной' },
			{ phone: second, note: 'Рабочий' }
		]
	});
	await page.goto('/orders?q=' + model);
	const urls: string[] = [];
	page.on('request', (req) => {
		if (new URL(req.url()).pathname === '/api/v1/clients/' + order.client_id)
			urls.push(req.method());
	});
	await page
		.getByRole('gridcell', { name: String(order.id), exact: true })
		.click({ button: 'right' });
	await command(page, 'Скопировать').focus();
	await page.keyboard.press('ArrowRight');
	const phone = command(page, 'Скопировать телефон');
	await expect(phone).toBeVisible();
	expect(urls).toEqual([]);
	await phone.click();
	const choice = page.getByRole('menuitem', { name: /Рабочий/ });
	await expect(choice).toBeVisible();
	expect(urls).toEqual(['GET']);
	expect(await copied(page)).toBeUndefined();
	await choice.click();
	await expect.poll(() => copied(page)).toBe(second);
});

test('клавиатура и кнопка меню в заголовке таблицы', async ({ page, request }) => {
	const model = uniq('K');
	await createOrder(request, { model });
	await page.goto('/orders?q=' + model);
	const grid = page.getByRole('grid', { name: 'Заказы' });
	await expect(grid.getByText(model, { exact: false }).first()).toBeVisible();
	await grid.press('Home');
	await grid.press('Shift+F10');
	await expect(command(page, 'Скопировать для клиента')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(grid).toBeFocused();
	const header = grid.getByRole('columnheader', { name: 'Принят', exact: true });
	await header.click({ button: 'right' });
	await command(page, 'По возрастанию').click();
	await expect(header).toHaveAttribute('aria-sort', 'ascending');
});
test('команда заказа открывает нужное поле, запчасти, предоплату и выдачу с подтверждением', async ({
	page,
	request
}) => {
	const model = uniq('CM');
	const order = await createOrder(request, { model });
	for (const name of [
		'Добавить комментарий…',
		'Добавить запчасть…',
		'Внести предоплату…',
		'Выдать…'
	]) {
		await page.goto('/orders?q=' + model);
		const cell = page.getByRole('gridcell', { name: String(order.id), exact: true });
		await cell.click({ button: 'right' });
		await command(page, name).click();
		if (name === 'Добавить комментарий…') {
			await expect(
				orderPanel(page, order.id).getByRole('textbox', { name: 'Новая запись' })
			).toBeFocused();
		} else {
			const expected =
				name === 'Выдать…'
					? 'Выдача заказа № ' + order.id
					: name === 'Добавить запчасть…'
						? 'Запчасть со склада'
						: 'Предоплата по заказу № ' + order.id;
			const dialog = page.getByRole('dialog', { name: expected });
			await expect(dialog).toBeVisible();
			await page.keyboard.press('Escape');
			await expect(dialog).toBeHidden();
		}
	}
	const response = await request.get('/api/v1/orders/' + order.id);
	expect(await response.json()).toMatchObject({
		status_id: order.status_id,
		paid: 0,
		version: order.version
	});
});
test('клиент и обрезанная ячейка, переходы и подменю по клавиатуре', async ({ page, request }) => {
	const model = uniq('CM');
	const clientName = 'Анонимный ' + model;
	const malfunction = 'Диагностика дисплея. '.repeat(11) + 'Проверить шлейф';
	const order = await createOrder(request, { model, clientName, malfunction });
	await page.goto('/orders?q=' + model);
	const cell = page.getByRole('gridcell', { name: malfunction, exact: true });
	await cell.click({ button: 'right' });
	await command(page, 'Скопировать значение ячейки').click();
	await expect.poll(() => copied(page)).toBe(malfunction);
	await cell.click({ button: 'right' });
	await command(page, 'Клиент').focus();
	await page.keyboard.press('ArrowRight');
	await command(page, 'Открыть карточку клиента').click();
	await expect(page).toHaveURL(new RegExp('clients\\?client=' + order.client_id));
	await page.goto('/clients?q=' + model);
	const customer = page.getByRole('gridcell').filter({ hasText: model }).first();
	await customer.click({ button: 'right' });
	await command(page, 'Скопировать ФИО').click();
	await expect.poll(() => copied(page)).toBe(clientName);
	await customer.click({ button: 'right' });
	await command(page, 'Последний заказ').click();
	await expect(orderPanel(page, order.id)).toBeVisible();
});

test('поиск похожих сверяет и второй телефон, сохраняет фильтр и отметки', async ({
	page,
	request
}) => {
	const marker = uniq('Похож');
	const common = uniqPhone();
	const base = await createClient(request, {
		full_name: 'Проверяемый ' + marker,
		phones: [
			{ phone: uniqPhone(), note: '' },
			{ phone: common, note: '' }
		]
	});
	const matches = [uniq('Первый'), uniq('Второй')];
	for (const full_name of matches)
		await createClient(request, { full_name, phones: [{ phone: common, note: '' }] });
	await page.goto('/clients?q=' + encodeURIComponent(marker));
	const grid = page.getByRole('grid', { name: 'Клиенты' });
	const row = grid.getByRole('row').filter({ hasText: marker });
	const marked = row.getByRole('checkbox');
	await marked.check();
	await row.getByText(marker, { exact: false }).click({ button: 'right' });
	await command(page, 'Найти похожих').click();
	const panel = page.getByRole('dialog').filter({ hasText: 'То же имя или общий телефон' });
	for (const name of matches) await expect(panel.getByText(name)).toBeVisible();
	const search = new URL(page.url()).searchParams;
	expect(search.get('client')).toBe(String(base.id));
	expect(search.get('q')).toBe(marker);
	await expect(marked).toBeChecked();
});

const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

async function addCommand(page: Page, name: string, template: string) {
	await button(page, 'Новый шаблон').click();
	await page.getByLabel('Название пункта', { exact: true }).fill(name);
	await page.getByLabel('Текст шаблона', { exact: true }).fill(template);
}
async function save(page: Page) {
	await button(page, 'Сохранить').click();
	await expect(page.getByText('Меню сохранены', { exact: true })).toBeVisible();
}

test('без Web Locks две вкладки сохраняют одну редакцию и оставляют второй черновик', async ({
	page,
	context
}) => {
	await context.addInitScript(() => {
		Object.defineProperty(navigator, 'locks', { value: undefined });
	});
	const other = await context.newPage();
	const tabs = [page, other];
	await Promise.all(
		tabs.map(async (tab, index) => {
			await tab.goto('/settings/context-menus');
			await addCommand(tab, 'Вкладка ' + index, '{заказ.номер}');
		})
	);
	await Promise.all(tabs.map((tab) => button(tab, 'Сохранить').click()));
	const outcomes = await Promise.all(
		tabs.map(async (tab) => {
			const saved = tab.getByText('Меню сохранены', { exact: true });
			const conflict = tab.getByText(/Меню изменены в другой вкладке/);
			await expect(saved.or(conflict)).toBeVisible();
			return saved.isVisible();
		})
	);
	expect(outcomes.filter(Boolean)).toHaveLength(1);
	const winner = outcomes.indexOf(true);
	const loser = tabs[1 - winner]!;
	await expect(button(loser, 'Вкладка ' + (1 - winner))).toBeVisible();
	await button(loser, 'Загрузить с компьютера').click();
	await expect(button(loser, 'Вкладка ' + winner)).toBeVisible();
	await expect(button(loser, 'Вкладка ' + (1 - winner))).toHaveCount(0);
});

test('настройка с поля заказа переживает перезагрузку и читает пароль только по выбору', async ({
	page,
	request
}) => {
	const model = uniq('CM');
	const order = await createOrder(request, {
		model,
		device_password: 'образец',
		internal_comment: 'Согласовать объём'
	});
	const url = '/orders?q=' + model;
	const cell = page.getByRole('gridcell', { name: String(order.id), exact: true });
	await page.goto(url);
	await cell.click({ button: 'right' });
	await command(page, 'Настроить меню…').click();
	await expect(page).toHaveURL(/settings\/context-menus\?section=orders/);
	const help = button(page, 'Что такое «Контекстные меню»');
	await help.click();
	const guide = page.getByRole('dialog', { name: 'Контекстные меню', exact: true });
	await expect(guide).toContainText('Shift+F10');
	await expect(guide).toContainText('Скопировать для клиента');
	await page.keyboard.press('Escape');
	await expect(help).toBeFocused();
	await addCommand(page, 'Сведения для ремонта', '{заказ.внутренний_комментарий}\nКод — ');
	await page.getByRole('searchbox', { name: 'Поиск полей' }).fill('пароль');
	await button(page, 'Вставить «Пароль устройства»').click();
	await save(page);
	await page.goto(url);
	const calls: string[] = [];
	page.on('request', (req) => {
		if (new URL(req.url()).pathname === '/api/v1/orders/' + order.id) calls.push(req.method());
	});
	await cell.click({ button: 'right' });
	await expect(command(page, 'Сведения для ремонта')).toBeVisible();
	expect(calls).toEqual([]);
	await command(page, 'Сведения для ремонта').click();
	await expect.poll(() => copied(page)).toBe('Согласовать объём\nКод — образец');
	expect(calls).toEqual(['GET']);
});

test('личное сочетание показывает обе записи мастера и копирует по подтверждению', async ({
	page,
	request
}) => {
	const model = uniq('Проверка');
	const order = await createOrder(request, { model });
	for (const body of ['Осмотр', 'Проверили шлейф']) {
		const response = await request.post(`/api/v1/orders/${order.id}/comments`, {
			data: { body, request_key: uniq('note') }
		});
		await expect(response).toBeOK();
	}
	await page.goto('/settings/context-menus?section=orders');
	const label = 'Комментарий к ремонту';
	await addCommand(page, label, 'Ремонт № {заказ.номер}\n{заказ.комментарии}');
	await page.getByText('Показывать перед копированием', { exact: true }).click();
	await button(page, 'Назначить сочетание').click();
	const shortcut = 'ControlOrMeta+Alt+j';
	await page.keyboard.press(shortcut);
	await expect(button(page, 'Убрать сочетание')).toBeVisible();
	await save(page);
	await page.goto('/orders?q=' + encodeURIComponent(model));
	const grid = page.getByRole('grid', { name: 'Заказы' });
	await expect(grid.getByText(String(order.id), { exact: true })).toBeVisible();
	await grid.press('Home');
	await grid.press(shortcut);
	const preview = page.getByRole('dialog', { name: label });
	const text = await preview.getByRole('textbox').inputValue();
	expect(text.split('\n')[0]).toBe('Ремонт № ' + order.id);
	expect(text).toMatch(/Осмотр\n.*Проверили шлейф$/);
	expect(await copied(page)).toBeUndefined();
	await preview.getByRole('button', { name: 'Скопировать', exact: true }).click();
	await expect.poll(() => copied(page)).toBe(text);
	await expect(preview).toBeHidden();
});

test('правый край окна, выход из подменю и ручное копирование при недоступном буфере', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1100, height: 680 });
	const model = uniq('CM');
	const order = await createOrder(request, { model });
	await page.goto('/orders?q=' + model);
	const row = page
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(order.id), exact: true }) });
	const last = row.getByRole('gridcell').last();
	await last.scrollIntoViewIfNeeded();
	await last.click({ button: 'right' });
	const menu = page.getByRole('menu', { name: 'Заказы', exact: true });
	await expect(menu).toBeInViewport({ ratio: 1 });
	// Если меню помещается в окно, место над строкой тоже должно использоваться.
	await expect(command(page, 'Настроить меню…')).toBeInViewport({ ratio: 1, timeout: 3000 });
	await command(page, 'Скопировать').hover();
	await expect(command(page, 'Номер заказа')).toBeInViewport({ ratio: 1 });
	await page.keyboard.press('Escape');
	await expect(menu).toBeVisible();
	await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', { value: undefined }));
	await command(page, 'Скопировать для клиента').click();
	const dialog = page.getByRole('dialog', { name: 'Скопировать для клиента' });
	await expect(dialog.getByRole('textbox')).toHaveValue(new RegExp('Заказ № ' + order.id));
	await dialog.getByRole('button', { name: 'Выделить всё' }).click();
	const selected = await dialog
		.getByRole('textbox')
		.evaluate((e: HTMLTextAreaElement) => e.value.slice(e.selectionStart, e.selectionEnd));
	expect(selected).toContain(model);
});

test.describe('Узкий список', () => {
	const screen = { width: 360, height: 720 };
	test.use({ screen, viewport: screen, hasTouch: true });
	test('меню карточек помещается в окно, обычное касание по-прежнему открывает заказ', async ({
		page,
		request
	}) => {
		const model = uniq('Phone');
		const name = uniq('Клиент');
		const order = await createOrder(request, { model, clientName: name });
		await page.goto('/clients?q=' + name);
		const client = page.getByRole('button', { name: new RegExp(name) });
		await client.click({ button: 'right' });
		await expect(page.getByRole('menu', { name: 'Клиенты', exact: true })).toBeInViewport({
			ratio: 1
		});
		await command(page, 'Скопировать ФИО').tap();
		await expect.poll(() => copied(page)).toBe(name);
		await page.goto('/orders?q=' + model);
		const row = page.getByRole('button', { name: new RegExp('№ ' + order.id + '\\b') });
		await row.click({ button: 'right' });
		await expect(page.getByRole('menu', { name: 'Заказы', exact: true })).toBeInViewport({
			ratio: 1
		});
		await command(page, 'Скопировать для клиента').tap();
		await expect.poll(() => copied(page)).toContain(model);
		// Подменю шире свободного места справа и слева от карточки.
		await page.setViewportSize({ width: 320, height: 480 });
		await row.click({ button: 'right' });
		await command(page, 'Скопировать').tap();
		const number = command(page, 'Номер заказа');
		await expect(number).toBeInViewport({ ratio: 1 });
		await number.tap();
		await expect.poll(() => copied(page)).toBe(String(order.id));
		await row.tap();
		await expect(orderPanel(page, order.id)).toBeVisible();
	});
});

test.describe('Личные настройки', () => {
	test.use({ baseURL: 'http://127.0.0.1:4174' });
	test('меню сотрудника загружается на втором рабочем месте', async ({
		page,
		request,
		browser,
		baseURL
	}) => {
		const password = E2E_ADMIN_PASSWORD;
		const auth = await request.post('/api/v1/auth/login', {
			data: { login: E2E_ADMIN_LOGIN, password, device_label: 'Тест меню' }
		});
		await expect(auth).toBeOK();
		const headers = { Authorization: 'Bearer ' + (await auth.json()).token };
		const roles: Role[] = await (await request.get('/api/v1/roles', { headers })).json();
		const role_id = roles.find((r) => r.name === 'Мастер')!.id;
		const login = uniq('menutest');
		const created = await request.post('/api/v1/users', {
			headers,
			data: { login, password, display_name: login, is_master: true, role_id, can_sign_in: true }
		});
		await expect(created).toBeOK();
		await signIn(page, login, password);
		await page.goto('/settings/context-menus');
		await addCommand(page, 'В мастерскую', 'Для работ № {заказ.номер}');
		await save(page);
		const remote = await browser.newPage({ baseURL });
		try {
			await signIn(remote, login, password);
			await remote.goto('/settings/context-menus');
			await expect(button(remote, 'В мастерскую')).toBeVisible();
		} finally {
			await remote.close();
		}
	});
});
