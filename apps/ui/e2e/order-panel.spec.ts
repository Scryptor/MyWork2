import { expect, test, type APIRequestContext, type Page, type Route } from '@playwright/test';
import type { CurrentUser } from '$api/CurrentUser';
import type { Order } from '$api/Order';
import type { ServicePoint } from '$api/ServicePoint';
import {
	createOrder,
	deleteOrder,
	masterId,
	issueOnCredit,
	patchOrder,
	statusId,
	uniq
} from './support/api';
import { mod, orderPanel as panelOf } from './support/ui';

// The order panel on the server of 4173 (open mode: every permission). Each test makes its own orders
// with a unique model and opens them from the list narrowed to that model.

const gridOf = (page: Page) => page.getByRole('grid', { name: 'Заказы' });
// Each filtered list here has at most two rows. The left edge stays clear of the panel.
const belowRows = { x: 40, y: 200 };
const rowOf = (page: Page, id: number) =>
	gridOf(page)
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });
const toastsOf = (page: Page) => page.getByRole('status', { name: 'Уведомления' });
const statusesOf = (page: Page, id: number) =>
	panelOf(page, id).getByRole('radiogroup', { name: 'Статус' });

async function fetchOrder(request: APIRequestContext, id: number): Promise<Order> {
	const response = await request.get(`/api/v1/orders/${id}`);
	expect(response.ok()).toBe(true);
	return (await response.json()) as Order;
}

/** Opens the list narrowed to the marker (all statuses) and the order's panel from its row. */
async function openPanel(page: Page, marker: string, id: number) {
	await page.goto(`/orders?q=${encodeURIComponent(marker)}&chips=all`);
	await rowOf(page, id).getByRole('gridcell').nth(3).click();
	await expect(panelOf(page, id)).toBeVisible();
	// The fields are there once the order has come from the server.
	await expect(panelOf(page, id).getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
}

/** PATCH requests of one order. */
const patchesOf = (id: number) => (url: URL) => url.pathname === `/api/v1/orders/${id}`;
const isPatch = (route: Route) => route.request().method() === 'PATCH';

test('три списка над работами занимают один ряд, на телефоне место переносится', async ({
	page,
	request
}) => {
	const shop = uniq('Точка приёма');
	const created = await request.post('/api/v1/service-points', { data: { name: shop } });
	await expect(created).toBeOK();
	const point: ServicePoint = await created.json();
	const code = 'R' + uniq().slice(-6).toUpperCase();
	const label = uniq('Шкаф для мониторов');
	const rack = await request.post('/api/v1/stock/racks', {
		data: { code, label, shelves: 2, cells_per_shelf: 2, service_point_id: point.id }
	});
	await expect(rack).toBeOK();
	const { id } = await rack.json();
	const order = await createOrder(request, {
		model: uniq('Ремонт'),
		service_point_id: point.id,
		master: uniq('Константин Соколов')
	});
	await openPanel(page, order.model, order.id);
	const panel = panelOf(page, order.id);
	const master = panel.getByRole('combobox', { name: 'Мастер', exact: true });
	const branch = panel.getByRole('combobox', { name: 'Точка', exact: true });
	const place = panel.getByRole('combobox', { name: 'Место устройства', exact: true });
	const fault = panel.getByRole('textbox', { name: 'Неисправность' });
	const work = panel.getByRole('textbox', { name: 'Выполненные работы' });
	const cell = `${code}-1-2`;
	await place.click();
	await page.getByRole('option', { name: `${cell} · ${label} · ${shop}`, exact: true }).click();
	await expect(place).toHaveText(cell);
	await expect
		.poll(async () => (await fetchOrder(request, order.id)).storage_cell)
		.toEqual({ rack_id: id, shelf: 1, cell: 2 });
	await expect(branch).toHaveText(shop);

	async function checkLayout(phone: boolean) {
		const masterBox = (await master.boundingBox())!;
		const pointBox = (await branch.boundingBox())!;
		const placeBox = (await place.boundingBox())!;
		const faultBox = (await fault.boundingBox())!;
		const workBox = (await work.boundingBox())!;
		expect(faultBox.y + faultBox.height).toBeLessThan(masterBox.y);
		expect(masterBox.x + masterBox.width).toBeLessThan(pointBox.x);
		expect(Math.abs(masterBox.y - pointBox.y)).toBeLessThan(1);
		if (phone) {
			expect(pointBox.y + pointBox.height).toBeLessThan(placeBox.y);
			expect(Math.abs(placeBox.x - masterBox.x)).toBeLessThan(1);
			const rowWidth = pointBox.x + pointBox.width - masterBox.x;
			expect(Math.abs(placeBox.width - rowWidth)).toBeLessThan(1);
		} else {
			expect(pointBox.x + pointBox.width).toBeLessThan(placeBox.x);
			expect(Math.abs(pointBox.y - placeBox.y)).toBeLessThan(1);
		}
		expect(placeBox.y + placeBox.height).toBeLessThan(workBox.y);
		expect(Math.abs(faultBox.x - workBox.x)).toBeLessThan(1);
		expect(Math.abs(faultBox.width - workBox.width)).toBeLessThan(1);
	}

	await checkLayout(false);
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(panel.getByRole('button', { name: 'Назад' })).toBeVisible();
	await checkLayout(true);
});

test('крупный масштаб на узком экране сохраняет контакт, действия и статус в границах панели', async ({
	page,
	request
}) => {
	await page.addInitScript(() =>
		localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
	);
	const order = await createOrder(request, {
		model: uniq('Масштаб'),
		status_id: await statusId(request, 'Согласование с клиентом')
	});
	await openPanel(page, order.model, order.id);
	const panel = panelOf(page, order.id);
	await page.setViewportSize({ width: 320, height: 850 });
	const status = panel.getByRole('button', { name: 'Статус: Согласование с клиентом' });
	await expect(status).toBeVisible();
	await panel.getByRole('button', { name: 'Сведения об устройстве' }).click();
	await expect(panel.getByRole('button', { name: 'Добавить пароль…' })).toBeVisible();
	await page.evaluate(() => document.fonts.ready);
	const phone = panel.getByRole('region', { name: 'Клиент' }).getByRole('link', { name: /^\+7/ });
	await expect(phone).toBeVisible();
	expect(
		await phone.evaluate((el) => el.clientHeight / parseFloat(getComputedStyle(el).lineHeight))
	).toBeLessThan(2);
	for (const section of [
		panel,
		panel.getByRole('region', { name: 'Деньги' }),
		panel.getByRole('region', { name: 'Сведения об устройстве' })
	]) {
		expect(await section.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
	}
});

test('a late device password can be added, cancelled and changed in the panel', async ({
	page,
	request
}) => {
	const marker = uniq('M');
	const o = await createOrder(request, { model: marker });
	await openPanel(page, marker, o.id);
	const panel = panelOf(page, o.id);
	const dialog = page.getByRole('dialog', { name: 'Пароль устройства', exact: true });
	await panel.getByRole('button', { name: 'Сведения об устройстве' }).click();
	await panel.getByRole('button', { name: 'Добавить пароль…' }).click();
	const input = dialog.getByLabel('Новый пароль', { exact: true });
	await input.fill('test-1234');
	await dialog.getByRole('button', { name: /^Сохранить/ }).click();
	await expect
		.poll(async () => (await fetchOrder(request, o.id)).device_password)
		.toBe('test-1234');
	await expect(panel.getByText('test-1234', { exact: false })).toHaveCount(0);
	const edit = panel.getByRole('button', { name: 'Изменить пароль…' });
	await edit.click();
	await expect(input).toHaveAttribute('type', 'password');
	await input.fill('test-cancel');
	await dialog.getByRole('button', { name: 'Отмена' }).click();
	await edit.click();
	await expect(input).toHaveValue('test-1234');
	await input.fill('test-5678');
	await input.press(`${await mod(page)}+Enter`);
	await expect(dialog).toBeHidden();
	await expect(page.getByRole('dialog', { name: /^Выдача заказа/ })).toHaveCount(0);
	await expect
		.poll(async () => (await fetchOrder(request, o.id)).device_password)
		.toBe('test-5678');
	await panel.getByRole('button', { name: 'Показать пароль' }).click();
	await expect(panel.getByText('Пароль test-5678')).toBeVisible();
});

test('в панели можно задать графический ключ без пароля и изменить их вместе', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M') });
	await openPanel(page, o.model, o.id);
	const panel = panelOf(page, o.id);
	const dialog = page.getByRole('dialog', { name: 'Пароль устройства', exact: true });
	const field = dialog.getByRole('button', { name: 'Графический ключ', exact: true });
	const grid = page.getByRole('dialog', { name: 'Графический ключ', exact: true });
	const save = dialog.getByRole('button', { name: /^Сохранить/ });
	const edit = panel.getByRole('button', { name: 'Изменить пароль…' });

	await panel.getByRole('button', { name: 'Сведения об устройстве' }).click();
	await panel.getByRole('button', { name: 'Добавить пароль…' }).click();
	await expect(field).toHaveText('Не задан');
	await field.click();
	for (const n of [1, 5, 9, 6]) {
		await grid.getByRole('button', { name: `Точка ${n}` }).click();
	}
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(field).toHaveText('Задан, 4 точки');
	expect((await fetchOrder(request, o.id)).device_pattern).toBe('');
	await save.click();
	await expect(panel.getByText('Ключ ••••')).toBeVisible();
	const saved = await fetchOrder(request, o.id);
	expect(saved).toMatchObject({ device_pattern: '1596', device_password: '' });

	await edit.click();
	await field.click();
	await grid.getByRole('button', { name: 'Сбросить' }).click();
	await grid.getByRole('button', { name: 'Готово' }).click();
	await dialog.getByRole('button', { name: 'Отмена' }).click();
	await edit.click();
	await expect(field).toHaveText('Задан, 4 точки');
	await field.click();
	await grid.getByRole('button', { name: 'Точка 3' }).click();
	await grid.getByRole('button', { name: 'Готово' }).click();
	await dialog.getByLabel('Новый пароль', { exact: true }).fill('test-panel');
	await save.click();
	await expect
		.poll(() => fetchOrder(request, o.id))
		.toMatchObject({
			device_pattern: '15963',
			device_password: 'test-panel',
			version: saved.version + 1
		});
});

test('при конфликте графического ключа панель скрывает точки и даёт подтвердить удаление', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M'), device_pattern: '1596' });
	await openPanel(page, o.model, o.id);
	const panel = panelOf(page, o.id);
	await panel.getByRole('button', { name: 'Сведения об устройстве' }).click();
	await panel.getByRole('button', { name: 'Изменить пароль…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Пароль устройства', exact: true });
	await dialog.getByRole('button', { name: 'Графический ключ', exact: true }).click();
	const grid = page.getByRole('dialog', { name: 'Графический ключ', exact: true });
	await grid.getByRole('button', { name: 'Сбросить' }).click();
	await grid.getByRole('button', { name: 'Готово' }).click();
	await patchOrder(request, o.id, { device_pattern: '7536' });
	await dialog.getByRole('button', { name: /^Сохранить/ }).click();
	const dispute = panel.getByRole('group', { name: /^Графический ключ:/ });
	await expect(dispute).toContainText('Там: ••••');
	await expect(panel).not.toContainText('7 · 5 · 3 · 6');
	await dispute.getByRole('button', { name: 'Оставить моё' }).click();
	await expect(panel.getByRole('button', { name: 'Добавить пароль…' })).toBeVisible();
	expect((await fetchOrder(request, o.id)).device_pattern).toBe('');
});

test('a read-only panel keeps the device password masked and has no edit action', async ({
	page,
	request
}) => {
	const marker = uniq('M');
	const o = await createOrder(request, { model: marker, device_password: 'test-readonly' });
	await page.route('**/api/v1/auth/me', async (route) => {
		const response = await route.fetch();
		const me: CurrentUser = await response.json();
		await route.fulfill({
			response,
			json: { ...me, permissions: me.permissions.filter((p) => p !== 'orders_edit') }
		});
	});
	await openPanel(page, marker, o.id);
	const panel = panelOf(page, o.id);
	await panel.getByRole('button', { name: 'Сведения об устройстве' }).click();
	await expect(panel.getByRole('button', { name: 'Показать пароль' })).toBeVisible();
	await expect(panel.getByRole('button', { name: /(?:Добавить|Изменить) пароль/ })).toHaveCount(0);
	await expect(panel.getByText('test-readonly', { exact: false })).toHaveCount(0);
});

test('без права на кассу в деньгах видна предоплата, но нельзя её внести', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M'), prepayment: 50_000 });
	await page.route('**/api/v1/auth/me', async (route) => {
		const response = await route.fetch();
		const me: CurrentUser = await response.json();
		await route.fulfill({
			response,
			json: { ...me, permissions: me.permissions.filter((p) => p !== 'cash') }
		});
	});
	await openPanel(page, o.model, o.id);
	const money = panelOf(page, o.id).getByRole('region', { name: 'Деньги' });
	await expect(money).toContainText('Предоплата 500 ₽');
	await expect(money.getByRole('button', { name: 'Внести предоплату…' })).toHaveCount(0);
});

test('edits save by themselves and survive a reload', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m, malfunction: 'Не включается' });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	const field = panel.getByRole('textbox', { name: 'Неисправность' });
	await expect(field).toHaveValue('Не включается');
	await field.fill('Не включается!');
	await expect(panel.getByText('Сохраняю…')).toBeVisible();
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	expect((await fetchOrder(request, o.id)).malfunction).toBe('Не включается!');

	await page.reload();
	await rowOf(page, o.id).getByRole('gridcell').nth(3).click();
	await expect(panelOf(page, o.id).getByRole('textbox', { name: 'Неисправность' })).toHaveValue(
		'Не включается!'
	);
});

test('завершение сохранения не сдвигает кнопку скидки под указателем', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M'), prepayment: 50_000 });
	await openPanel(page, o.model, o.id);
	const panel = panelOf(page, o.id);
	const price = panel.getByRole('textbox', { name: 'Базовая цена' });
	const percent = panel.getByRole('button', { name: 'Скидка в процентах' });
	const gate = Promise.withResolvers<void>();
	await page.route(patchesOf(o.id), async (route) => {
		if (isPatch(route)) await gate.promise;
		await route.continue();
	});
	await price.fill('4300');
	await price.blur();
	await expect(panel.getByText('Сохраняю…')).toBeVisible();
	await percent.scrollIntoViewIfNeeded();
	const before = await percent.boundingBox();
	gate.resolve();
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	expect(before).not.toBeNull();
	expect(await percent.boundingBox()).toEqual(before);
});

test('стоимость заказа меняется при вводе скидки и срочности, платежи уменьшают только остаток', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M'), prepayment: 50_000 });
	await openPanel(page, o.model, o.id);
	const panel = panelOf(page, o.id);
	const total = panel.getByRole('status', { name: 'Итого за заказ' });
	const price = panel.getByRole('textbox', { name: 'Базовая цена' });
	const discount = panel.getByRole('textbox', { name: 'Скидка' });
	const urgency = panel.getByRole('textbox', { name: 'За срочность' });
	await expect(total).toContainText('—');
	await price.fill('4300');
	await panel.getByRole('textbox', { name: 'Расходы сервиса' }).fill('1400');
	await discount.fill('92,89');
	await expect(total).toContainText('4 207,11 ₽');
	await expect(total).toContainText('3 707,11 ₽');
	await expect(panel.getByText(/Если выбрать/)).toHaveCount(0);
	await panel.getByRole('button', { name: 'За срочность в процентах' }).click();
	await urgency.fill('10');
	await expect(total).toContainText('4 637,11 ₽');
	await expect(total).toContainText('4 137,11 ₽');
	await expect(price).toHaveValue(/^4\s300$/);

	await urgency.fill('10x');
	await expect(total).toContainText('—');
	await expect(total).not.toContainText('4 637,11 ₽');
	await urgency.fill('10');
	await panel.getByRole('button', { name: 'Скидка в процентах' }).click();
	await expect(discount).toHaveValue('2,16');
	await expect(total).toContainText('4 637,12 ₽');
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await page.goto(`/orders/${o.id}`);
	const cardTotal = page.getByRole('status', { name: 'Итого за заказ' });
	await expect(cardTotal).toContainText('4 637,12 ₽');
	await expect(cardTotal).toContainText('4 137,12 ₽');
	await page.getByRole('textbox', { name: 'Базовая цена' }).fill('0');
	await expect(cardTotal).toContainText('Переплата');
	await expect(cardTotal).toContainText('500 ₽');
});

test('переключение скидки из рублей в проценты и обратно сохраняет сумму заказа', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M') });
	await patchOrder(request, o.id, { final_price: 600_000 });
	await openPanel(page, o.model, o.id);
	const panel = panelOf(page, o.id);
	const discount = panel.getByRole('textbox', { name: 'Скидка' });
	await discount.fill('600');
	await panel.getByRole('button', { name: 'Скидка в процентах' }).click();
	await expect(discount).toHaveValue('10');
	await expect
		.poll(() => fetchOrder(request, o.id))
		.toMatchObject({
			discount: 60_000,
			discount_rule: { percent_bps: 1000 }
		});

	await panel.getByRole('button', { name: 'Скидка суммой' }).click();
	await expect(discount).toHaveValue('600');
	await expect
		.poll(() => fetchOrder(request, o.id))
		.toMatchObject({
			discount: 60_000,
			discount_rule: { amount: 60_000 }
		});
});

test('the point of an order changes from the panel and history says where it went', async ({
	page,
	request
}) => {
	const tag = uniq();
	const point = async (name: string) => {
		const created = await request.post('/api/v1/service-points', { data: { name } });
		expect(created.ok(), await created.text()).toBe(true);
		return (await created.json()) as ServicePoint;
	};
	const center = await point(`Центр ${tag}`);
	const north = await point(`Север ${tag}`);
	const m = uniq('M');
	const o = await createOrder(request, { model: m, service_point_id: center.id });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	const select = panel.getByRole('combobox', { name: 'Точка', exact: true });
	await expect(select).toHaveText(center.name);

	await select.click();
	await page.getByRole('option', { name: north.name, exact: true }).click();
	await expect(select).toHaveText(north.name);
	await panel.getByRole('button', { name: /Даты и сотрудники/ }).click();
	await expect(
		page
			.getByRole('dialog', { name: 'Даты и сотрудники', exact: true })
			.getByText(north.name, { exact: true })
	).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel.getByText(`Перемещён: «${center.name}» → «${north.name}»`)).toBeVisible();
	expect((await fetchOrder(request, o.id)).service_point_id).toBe(north.id);

	await page.reload();
	await rowOf(page, o.id).getByRole('gridcell').nth(3).click();
	await expect(
		panelOf(page, o.id).getByRole('combobox', { name: 'Точка', exact: true })
	).toHaveText(north.name);
});

test('typing during a slow save keeps the text', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	const field = panel.getByRole('textbox', { name: 'Выполненные работы' });

	// Ответ на первую запись отпустим после ввода остатка слова. Вторая
	// запись уйдёт, когда очередь обработает первый ответ.
	const gates = [Promise.withResolvers<void>(), Promise.withResolvers<void>()] as const;
	const patches = patchesOf(o.id);
	let sent = 0;
	await page.route(patches, async (route) => {
		if (isPatch(route)) await gates[sent++]?.promise;
		await route.continue();
	});
	const nextPatch = () =>
		page.waitForRequest((r) => r.method() === 'PATCH' && patches(new URL(r.url())));
	try {
		await field.click();
		const first = nextPatch();
		await page.keyboard.type('не за');
		await first;
		const second = nextPatch();
		await page.keyboard.type('ряжается');
		gates[0].resolve();
		await second;
		expect(await field.inputValue()).toBe('не заряжается');
	} finally {
		for (const gate of gates) gate.resolve();
	}
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await expect(field).toHaveValue('не заряжается');
	expect((await fetchOrder(request, o.id)).work_done).toBe('не заряжается');
});

test('a space or a new line typed before a save stays: the next word does not stick', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	const field = panel.getByRole('textbox', { name: 'Выполненные работы' });
	const isPatch = (r: { request: () => { method: () => string } }) =>
		r.request().method() === 'PATCH';

	await field.click();
	let saved = page.waitForResponse(isPatch);
	await page.keyboard.type('Замена ');
	await saved;
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	// The server keeps «Замена»; the field keeps the space.
	expect((await fetchOrder(request, o.id)).work_done).toBe('Замена');
	await expect(field).toHaveValue('Замена ');
	await page.keyboard.type('разъёма');
	await expect(field).toHaveValue('Замена разъёма');
	await expect.poll(async () => (await fetchOrder(request, o.id)).work_done).toBe('Замена разъёма');

	saved = page.waitForResponse(isPatch);
	await page.keyboard.press('Enter');
	await saved;
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await page.keyboard.type('Пайка');
	await expect(field).toHaveValue('Замена разъёма\nПайка');
	await expect
		.poll(async () => (await fetchOrder(request, o.id)).work_done)
		.toBe('Замена разъёма\nПайка');

	// Leaving the field shows the text as the server keeps it.
	await page.keyboard.type(' ');
	await page.keyboard.press('Tab');
	await expect(field).toHaveValue('Замена разъёма\nПайка');
});

test('switching to another window keeps the space typed last', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const field = panelOf(page, o.id).getByRole('textbox', { name: 'Выполненные работы' });

	await field.click();
	const saved = page.waitForResponse((r) => r.request().method() === 'PATCH');
	await page.keyboard.type('Замена ');
	await saved;
	// Alt-Tab: the field loses focus and nothing else on the page gets it.
	await field.evaluate((el) => (el as HTMLElement).blur());
	await page.waitForTimeout(100);
	// Back in the window: the caret is where it was.
	await field.evaluate((el) => {
		const area = el as HTMLTextAreaElement;
		area.focus();
		area.setSelectionRange(area.value.length, area.value.length);
	});
	await page.keyboard.type('разъёма');
	await expect(field).toHaveValue('Замена разъёма');
	await expect.poll(async () => (await fetchOrder(request, o.id)).work_done).toBe('Замена разъёма');
});

test('offline save shows retry and retry saves', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	const field = panel.getByRole('textbox', { name: 'Выполненные работы' });

	const patches = patchesOf(o.id);
	await page.route(patches, (route) =>
		isPatch(route) ? route.abort('internetdisconnected') : route.continue()
	);
	await field.fill('Замена разъёма');
	await expect(panel.getByText('Не сохранено')).toBeVisible();
	await expect(field).toHaveValue('Замена разъёма');

	// Each attempt to close tries saving again. Wait for that attempt, not the previous error.
	for (const close of [
		() => page.keyboard.press('Escape'),
		() => gridOf(page).click({ position: belowRows })
	]) {
		const retry = page.waitForEvent(
			'requestfailed',
			(req) => req.method() === 'PATCH' && patches(new URL(req.url()))
		);
		await close();
		await retry;
		await expect(panel.getByText('Не сохранено')).toBeVisible();
		await expect(field).toHaveValue('Замена разъёма');
	}
	expect((await fetchOrder(request, o.id)).work_done).toBe(o.work_done);

	await page.unroute(patches);
	await panel.getByRole('button', { name: 'Повторить' }).click();
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	expect((await fetchOrder(request, o.id)).work_done).toBe('Замена разъёма');
});

test('closing the tab with unsaved text in the panel asks first', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	await page.route(patchesOf(o.id), (route) =>
		isPatch(route) ? route.abort('internetdisconnected') : route.continue()
	);
	await panel.getByRole('textbox', { name: 'Выполненные работы' }).fill('Замена кнопки');
	await expect(panel.getByText('Не сохранено')).toBeVisible();
	const asked = page.waitForEvent('dialog');
	await page.close({ runBeforeUnload: true });
	const dialog = await asked;
	expect(dialog.type()).toBe('beforeunload');
	await dialog.dismiss();
	expect(page.isClosed()).toBe(false);
});

test('reloading with nothing left to save does not ask', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	await panel.getByRole('textbox', { name: 'Выполненные работы' }).fill('Чистка');
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	let asked = false;
	page.on('dialog', (d) => {
		asked = true;
		void d.dismiss();
	});
	await page.reload();
	await expect(gridOf(page)).toBeVisible();
	expect(asked).toBe(false);
});

test('an order deleted elsewhere: own edits can be dropped and the panel closes', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	await deleteOrder(request, o.id);
	const field = panel.getByRole('textbox', { name: 'Выполненные работы' });
	await field.fill('Замена кнопки');
	await expect(panel.getByText('Не сохранено: заказ удалён')).toBeVisible();
	// Sending again cannot help: no «Повторить».
	await expect(panel.getByRole('button', { name: 'Повторить' })).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(panel).toBeVisible();

	await panel.getByRole('button', { name: 'Отбросить мои правки' }).click();
	await expect(field).toHaveValue('');
	await expect(panel.getByText(/^Не сохранено/)).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
});

test('conflict callout lets me take the new value', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m, malfunction: 'Не включается' });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	const field = panel.getByRole('textbox', { name: 'Неисправность' });
	const comment = panel.getByRole('textbox', { name: 'Комментарий (только для сервиса)' });

	// Another computer changes the same field and another one.
	await patchOrder(request, o.id, {
		malfunction: 'Не включается после падения',
		internal_comment: 'Клиент торопится'
	});
	await field.fill('Не включается, разбит экран');
	const callout = panel.getByText('Заказ изменили на другом компьютере');
	await expect(callout).toBeVisible();
	// What only the other computer changed is taken at once.
	await expect(comment).toHaveValue('Клиент торопится');
	await expect(field).toHaveValue('Не включается, разбит экран');

	await panel.getByRole('button', { name: 'Взять новое' }).click();
	await expect(field).toHaveValue('Не включается после падения');
	await expect(callout).toBeHidden();
	await expect(panel.getByText('Не сохранено')).toHaveCount(0);
	expect((await fetchOrder(request, o.id)).malfunction).toBe('Не включается после падения');

	// «Оставить моё» sends own text over the new version.
	await patchOrder(request, o.id, { malfunction: 'Снова чужое' });
	await field.fill('Моё окончательное');
	await expect(callout).toBeVisible();
	await panel.getByRole('button', { name: 'Оставить моё' }).click();
	await expect(callout).toBeHidden();
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	expect((await fetchOrder(request, o.id)).malfunction).toBe('Моё окончательное');
});

test('moving on over an undecided dispute asks first: stay, or drop and go', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const older = await createOrder(request, { model: m });
	const newer = await createOrder(request, { model: m, malfunction: 'Не включается' });
	await openPanel(page, m, newer.id);
	const panel = panelOf(page, newer.id);
	const field = panel.getByRole('textbox', { name: 'Неисправность' });
	await patchOrder(request, newer.id, { malfunction: 'Не включается после падения' });
	await field.fill('Не включается, разбит экран');
	await expect(panel.getByText('Заказ изменили на другом компьютере')).toBeVisible();

	await page.keyboard.press('Alt+ArrowDown');
	const ask = page.getByRole('alertdialog', { name: 'Есть несохранённый спор' });
	await expect(ask).toBeVisible();
	await ask.getByRole('button', { name: 'Остаться' }).click();
	await expect(ask).toBeHidden();
	await expect(panel).toBeVisible();
	await expect(field).toHaveValue('Не включается, разбит экран');

	await page.keyboard.press('Alt+ArrowDown');
	await expect(ask).toBeVisible();
	await ask.getByRole('button', { name: 'Отбросить и перейти' }).click();
	await expect(panelOf(page, older.id)).toBeVisible();
	expect((await fetchOrder(request, newer.id)).malfunction).toBe('Не включается после падения');
});

test('status change shows a toast and undo restores it', async ({ page, request }) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	const m = uniq('M');
	const diag = await statusId(request, 'Диагностика');
	const ready = await statusId(request, 'Готов');
	const o = await createOrder(request, { model: m, status_id: diag });
	await openPanel(page, m, o.id);
	const statuses = statusesOf(page, o.id);
	await expect(statuses.getByRole('radio', { name: 'Диагностика' })).toBeChecked();

	await statuses.getByRole('radio', { name: 'Готов' }).check();
	await expect(toastsOf(page)).toContainText(`№ ${o.id} → Готов`);
	await expect(statuses.getByRole('radio', { name: 'Готов' })).toBeChecked();
	await expect(rowOf(page, o.id)).toContainText('Готов');
	expect((await fetchOrder(request, o.id)).status_id).toBe(ready);

	await toastsOf(page).getByRole('button', { name: 'Отменить' }).click();
	await expect(statuses.getByRole('radio', { name: 'Диагностика' })).toBeChecked();
	await expect(rowOf(page, o.id)).toContainText('Диагностика');
	expect((await fetchOrder(request, o.id)).status_id).toBe(diag);
});

test('Alt+↓ moves to the next order and money typed does not leak into it', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const older = await createOrder(request, { model: m });
	const newer = await createOrder(request, { model: m });
	await patchOrder(request, older.id, { final_price: 120000 });
	// Newest first: the older order is next after the newer one.
	await openPanel(page, m, newer.id);
	const total = panelOf(page, newer.id).getByRole('textbox', { name: 'Базовая цена' });
	await total.click();
	await page.keyboard.type('7777');
	await page.keyboard.press('Alt+ArrowDown');

	await expect(panelOf(page, older.id)).toBeVisible();
	const nextTotal = panelOf(page, older.id).getByRole('textbox', { name: 'Базовая цена' });
	await expect(nextTotal).toBeFocused();
	await expect(nextTotal).toHaveValue('1200');
	await page.keyboard.press('Tab');
	await expect(nextTotal).toHaveValue(/^1\s200$/);
	expect((await fetchOrder(request, newer.id)).final_price).toBe(777700);
	expect((await fetchOrder(request, older.id)).final_price).toBe(120000);
	await expect(rowOf(page, newer.id)).toContainText(/7\s777\s₽/);

	// Alt+↑ goes back and shows what was typed there.
	await page.keyboard.press('Alt+ArrowUp');
	await expect(panelOf(page, newer.id).getByRole('textbox', { name: 'Базовая цена' })).toHaveValue(
		/^7\s777$/
	);
});

test('status picker: arrows move focus, Space changes the status', async ({ page, request }) => {
	const m = uniq('M');
	const diag = await statusId(request, 'Диагностика');
	const o = await createOrder(request, { model: m, status_id: diag });
	await openPanel(page, m, o.id);
	const statuses = statusesOf(page, o.id);
	await statuses.getByRole('radio', { name: 'Диагностика' }).focus();
	await page.keyboard.press('ArrowRight');
	const next = statuses.getByRole('radio', { name: 'Согласование с клиентом' });
	await expect(next).toBeFocused();
	await expect(next).not.toBeChecked();
	await expect(statuses.getByRole('radio', { name: 'Диагностика' })).toBeChecked();
	await page.keyboard.press('Space');
	await expect(next).toBeChecked();
	await expect(toastsOf(page)).toContainText(`№ ${o.id} → Согласование с клиентом`);
	await expect(rowOf(page, o.id)).toContainText('Согласование с клиентом');
});

test('клик на пустом месте под заказами сначала убирает меню, затем сохраняет и закрывает заказ', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Фон') });
	await openPanel(page, order.model, order.id);
	const panel = panelOf(page, order.id);
	const grid = gridOf(page);
	const box = (await grid.boundingBox())!;
	const x = box.x + belowRows.x;
	const y = box.y + belowRows.y;
	for (const returnToStart of [false, true]) {
		await page.mouse.move(x, y);
		await page.mouse.down();
		await page.mouse.move(x, y + 60);
		if (returnToStart) await page.mouse.move(x, y);
		await page.mouse.up();
		await expect(panel).toBeVisible();
	}

	await panel.getByRole('button', { name: 'Разделы' }).click();
	const menu = page.getByRole('menu');
	await expect(menu).toBeVisible();
	// While the menu is open it owns pointer events, even over the list.
	await page.mouse.click(x, y);
	await expect(menu).toBeHidden();
	await expect(panel).toBeVisible();

	await panel.getByRole('textbox', { name: 'Выполненные работы' }).fill('Замена кнопки');
	await grid.click({ position: belowRows });
	await expect(panel).toBeHidden();
	expect((await fetchOrder(request, order.id)).work_done).toBe('Замена кнопки');
});

test('клик на пустом месте бокового меню закрывает заказ, фильтр и строки остаются доступны', async ({
	page,
	request
}) => {
	const model = uniq('Фон');
	const first = await createOrder(request, { model });
	const second = await createOrder(request, { model });
	await openPanel(page, model, first.id);
	await page
		.getByRole('searchbox', { name: 'Фильтр списка' })
		.click({ position: { x: 20, y: 10 } });
	await gridOf(page).click({ position: belowRows, modifiers: ['Shift'] });
	await expect(panelOf(page, first.id)).toBeVisible();
	await rowOf(page, second.id).getByRole('gridcell').nth(1).click();
	const panel = panelOf(page, second.id);
	await expect(panel.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();

	const sidebar = page.getByRole('navigation', { name: 'Разделы', exact: true });
	await sidebar.click({ position: { x: 20, y: 480 } });
	await expect(panel).toBeHidden();
});

test('Esc closes the panel and focus returns to the list, the row stays marked', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	await page.keyboard.press('Escape');
	await expect(panelOf(page, o.id)).toBeHidden();
	await expect(gridOf(page)).toBeFocused();
	await expect(rowOf(page, o.id)).toHaveAttribute('aria-current', 'true');
});

test('a wrong total in the issue dialog blocks issuing and names the field', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const ready = await statusId(request, 'Готов');
	const o = await createOrder(request, { model: m, status_id: ready, estimate_from: 405000 });
	await openPanel(page, m, o.id);
	await panelOf(page, o.id)
		.getByRole('button', { name: /^Выдать/ })
		.click();
	const dialog = page.getByRole('dialog', { name: `Выдача заказа № ${o.id}` });
	await expect(dialog).toBeVisible();
	const price = dialog.getByRole('textbox', { name: /^Базовая цена/ });
	await price.click();
	await price.fill('4 O5O');
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(dialog).toBeVisible();
	await expect(price).toHaveAttribute('aria-invalid', 'true');
	await expect(dialog.getByText('Неверная сумма: Базовая цена')).toBeVisible();
	await dialog.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
	await expect(dialog).toBeVisible();

	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(statusesOf(page, o.id).getByRole('radio', { name: 'Готов' })).toBeChecked();
	expect((await fetchOrder(request, o.id)).status_id).toBe(ready);
	await expect(toastsOf(page)).not.toContainText('→ Выдан');
});

test('issue fills required fields in the dialog, issues and undo brings it back', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const ready = await statusId(request, 'Готов');
	const issued = await statusId(request, 'Выдан');
	const o = await createOrder(request, { model: m, status_id: ready, prepayment: 50000 });
	await masterId(request, 'Тестов');
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	await panel.getByRole('button', { name: /^Выдать/ }).click();

	const dialog = page.getByRole('dialog', { name: `Выдача заказа № ${o.id}` });
	await expect(dialog).toBeVisible();
	const work = dialog.getByRole('textbox', { name: /^Выполненные работы/ });
	await expect(work).not.toHaveAttribute('aria-invalid', 'true');
	await expect(dialog.getByRole('combobox', { name: 'Гарантия' })).toHaveValue('30 дней');
	// При незаполненных полях сочетание проверяет форму и не раскрывает список.
	const result = dialog.getByRole('combobox', { name: 'Результат' });
	await result.focus();
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(dialog).toBeVisible();
	await expect(result).toHaveAttribute('aria-expanded', 'false');

	await expect(work).toHaveAttribute('aria-invalid', 'true');
	await expect(work).toBeFocused();
	await work.fill('Проверено');
	await dialog.getByRole('button', { name: 'Из справочника' }).click();
	const works = page.getByRole('dialog', { name: 'Типовые работы' });
	const search = works.getByRole('searchbox', { name: 'Найти работу' });
	await search.fill('разъем');
	await search.press('Enter');
	const connector = works.getByRole('button', { name: 'Замена разъёма зарядки' });
	await expect(connector).toHaveAttribute('aria-pressed', 'true');
	await connector.click();
	await search.clear();
	for (const name of ['Диагностика', 'Замена аккумулятора']) {
		await works.getByRole('button', { name, exact: true }).click();
	}
	await search.press(`${await mod(page)}+Enter`);
	await expect(works).toBeVisible();
	await search.press('Escape');
	await expect(works).toBeHidden();
	// The master is a user marked «Мастер»: chosen from the list.
	await dialog.getByRole('combobox', { name: /^Мастер/ }).click();
	await page.getByRole('option', { name: 'Тестов', exact: true }).click();
	const price = dialog.getByRole('textbox', { name: /^Базовая цена/ });
	await price.click();
	await price.fill('3500');
	await expect(dialog.getByText(/^К оплате/)).toHaveText(/^К оплате\s3\s000\s₽$/);
	await expect(dialog.getByRole('switch', { name: 'Принять оплату' })).toHaveCount(0);
	await expect(dialog.getByRole('textbox', { name: 'Платит сейчас' })).toHaveValue(/^3\s000$/);
	await dialog.getByRole('radio', { name: 'Наличные' }).check();
	await dialog.getByRole('button', { name: 'Выдать без печати', exact: true }).click();
	await expect(dialog).toBeHidden();
	await expect(toastsOf(page)).toContainText(`№ ${o.id} → Выдан`);
	// В обычном заказе нет ручного статуса гарантийного приёма. Выдача может поместиться в строке.
	await expect(
		statusesOf(page, o.id)
			.getByRole('radio', { name: 'Выдан', checked: true })
			.or(panel.getByRole('button', { name: 'Ещё: Выдан' }))
	).toBeVisible();
	await expect(panel.getByRole('button', { name: /^Выдать/ })).toHaveCount(0);
	const after = await fetchOrder(request, o.id);
	expect(after.status_id).toBe(issued);
	expect(after.issued_at).not.toBeNull();
	expect(after.work_done).toBe('Проверено\nДиагностика\nЗамена аккумулятора');
	expect(after.master).toBe('Тестов');
	expect(after.final_price).toBe(350000);
	expect(after.warranty).toBe('30 дней');

	await toastsOf(page).getByRole('button', { name: 'Отменить' }).click();
	await expect(statusesOf(page, o.id).getByRole('radio', { name: 'Готов' })).toBeChecked();
	await expect.poll(async () => (await fetchOrder(request, o.id)).issued_at).toBeNull();
	expect((await fetchOrder(request, o.id)).status_id).toBe(ready);
	await expect(toastsOf(page)).toContainText(/Платёж 3\s000\s₽ остался в заказе/);
	expect((await fetchOrder(request, o.id)).prepayment).toBe(350000);
});

test('an issued order goes back to work with the status it had before', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const ready = await statusId(request, 'Готов');
	const o = await createOrder(request, { model: m, status_id: ready, master: 'Тестов' });
	const filled = await patchOrder(request, o.id, { work_done: 'Чистка', final_price: 100000 });
	await issueOnCredit(request, filled);

	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	await expect(statusesOf(page, o.id)).toHaveAttribute('aria-disabled', 'true');
	await panel.getByRole('button', { name: 'Ещё действия' }).click();
	await page.getByRole('menuitem', { name: 'Вернуть в работу…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Вернуть в работу' });
	await expect(dialog.getByRole('combobox', { name: 'Статус' })).toHaveText('Готов');
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(dialog).toBeHidden();
	await expect(toastsOf(page)).toContainText(`№ ${o.id} → Готов`);
	await expect(statusesOf(page, o.id).getByRole('radio', { name: 'Готов' })).toBeChecked();
	expect((await fetchOrder(request, o.id)).status_id).toBe(ready);
});

test('Esc closes an open menu first, then the panel', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, { model: m });
	await openPanel(page, m, o.id);
	const panel = panelOf(page, o.id);
	await panel.getByRole('button', { name: 'Разделы' }).click();
	const menu = page.getByRole('menu');
	await expect(menu).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(menu).toBeHidden();
	await expect(panel).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
});

test.describe('on a phone', () => {
	test.use({ viewport: { width: 390, height: 844 } });

	test('phone panel calls and changes status', async ({ page, request }) => {
		const m = uniq('M');
		const diag = await statusId(request, 'Диагностика');
		const o = await createOrder(request, { model: m, status_id: diag, phone: '+79005550101' });
		await page.goto(`/orders?q=${encodeURIComponent(m)}`);
		await page.getByRole('button', { name: new RegExp(`№ ${o.id}(?!\\d)`) }).click();
		const panel = panelOf(page, o.id);
		await expect(panel).toBeVisible();
		await expect.poll(() => panel.boundingBox()).toEqual({ x: 0, y: 0, width: 390, height: 844 });
		await expect(panel.getByRole('button', { name: 'Назад' })).toBeVisible();

		const call = panel.getByRole('link', { name: /Позвонить/ });
		await expect(call).toHaveAttribute('href', 'tel:+79005550101');
		await expect(panel.getByRole('link', { name: '+7 900 555-01-01' })).toHaveAttribute(
			'href',
			'tel:+79005550101'
		);

		const button = panel.getByRole('button', { name: /^Статус/ });
		await expect(button).toContainText('Диагностика');
		await button.click();
		const list = page.getByRole('dialog', { name: 'Статус' });
		await expect(list).toBeVisible();
		await list.getByRole('button', { name: 'Готов', exact: true }).click();
		await expect(list).toBeHidden();
		await expect(button).toContainText('Готов');
		await expect(toastsOf(page)).toContainText(`№ ${o.id} → Готов`);
		expect((await fetchOrder(request, o.id)).status_id).toBe(await statusId(request, 'Готов'));
	});
	// A narrow window with a mouse: the status button keeps the compact size, the rows of the status list
	// (a phone-only dialog) keep the finger size.
	test('status button is compact and its choice rows are finger-sized on a mouse', async ({
		page,
		request
	}) => {
		const m = uniq('M');
		const o = await createOrder(request, { model: m });
		await page.goto(`/orders?q=${encodeURIComponent(m)}`);
		await page.getByRole('button', { name: new RegExp(`№ ${o.id}(?!\\d)`) }).click();
		const panel = panelOf(page, o.id);
		const button = panel.getByRole('button', { name: /^Статус/ });
		await expect(button).toBeVisible();
		const trigger = await button.boundingBox();
		expect(trigger!.height).toBeGreaterThanOrEqual(29);
		expect(trigger!.height).toBeLessThan(36);
		await button.click();
		const list = page.getByRole('dialog', { name: 'Статус' });
		const row = await list.getByRole('button', { name: 'Готов', exact: true }).boundingBox();
		expect(row!.height).toBeGreaterThanOrEqual(43.5);
		expect(row!.height).toBeLessThan(50);
	});
	test('bottom navigation and a full-screen panel with «←»', async ({ page, request }) => {
		const m = uniq('M');
		const o = await createOrder(request, { model: m });
		await page.goto(`/orders?q=${encodeURIComponent(m)}`);
		const bottom = page.getByRole('navigation', { name: 'Основная навигация' });
		await expect(bottom).toBeVisible();
		await expect(bottom.getByRole('link', { name: /Заказы/ })).toBeVisible();
		await expect(bottom.getByRole('button', { name: /Принять/ })).toBeVisible();
		await expect(bottom.getByRole('button', { name: /Ещё/ })).toBeVisible();

		await page.getByRole('button', { name: new RegExp(`№ ${o.id}(?!\\d)`) }).click();
		const panel = panelOf(page, o.id);
		await expect(panel).toBeVisible();
		await expect.poll(() => panel.boundingBox()).toEqual({ x: 0, y: 0, width: 390, height: 844 });
		await expect(panel.getByRole('button', { name: 'Назад' })).toBeVisible();
	});

	test('an issued status from the status list opens «Выдать»', async ({ page, request }) => {
		const m = uniq('M');
		const ready = await statusId(request, 'Готов');
		const o = await createOrder(request, { model: m, status_id: ready });
		await page.goto(`/orders?q=${encodeURIComponent(m)}&chips=all`);
		await page.getByRole('button', { name: new RegExp(`№ ${o.id}(?!\\d)`) }).click();
		const panel = panelOf(page, o.id);
		const button = panel.getByRole('button', { name: /^Статус/ });
		await button.click();
		await page
			.getByRole('dialog', { name: 'Статус' })
			.getByRole('button', { name: 'Выдан', exact: true })
			.click();
		const dialog = page.getByRole('dialog', { name: `Выдача заказа № ${o.id}` });
		await expect(dialog).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(dialog).toBeHidden();
		await expect(button).toContainText('Готов');
		expect((await fetchOrder(request, o.id)).status_id).toBe(ready);
	});

	test('«⋯» at the top gives an issued order back to work', async ({ page, request }) => {
		const m = uniq('M');
		const ready = await statusId(request, 'Готов');
		const o = await createOrder(request, { model: m, status_id: ready, master: 'Тестов' });
		const filled = await patchOrder(request, o.id, { work_done: 'Чистка', final_price: 100000 });
		await issueOnCredit(request, filled);
		const diag = await statusId(request, 'Диагностика');

		await page.goto(`/orders?q=${encodeURIComponent(m)}&chips=all`);
		await page.getByRole('button', { name: new RegExp(`№ ${o.id}(?!\\d)`) }).click();
		const panel = panelOf(page, o.id);
		const button = panel.getByRole('button', { name: /^Статус/ });
		await expect(button).toContainText('Выдан');
		await expect(button).toBeDisabled();
		await panel.getByRole('button', { name: 'Ещё действия' }).click();
		await page.getByRole('menuitem', { name: 'Вернуть в работу…' }).click();
		const dialog = page.getByRole('dialog', { name: 'Вернуть в работу' });
		await dialog.getByRole('combobox', { name: 'Статус' }).click();
		await page.getByRole('option', { name: 'Диагностика' }).click();
		await dialog.getByRole('button', { name: /^Вернуть/ }).click();
		await expect(dialog).toBeHidden();
		await expect(button).toContainText('Диагностика');
		await expect(button).toBeEnabled();
		await expect(toastsOf(page)).toContainText(`№ ${o.id} → Диагностика`);
		expect((await fetchOrder(request, o.id)).status_id).toBe(diag);
	});
});

test('разворот заказа сохраняет редактор, список и ширину меню', async ({ page, request }) => {
	const model = uniq('Панель');
	const { id } = await createOrder(request, { model });
	await page.setViewportSize({ width: 2056, height: 1258 });
	await page.goto('/orders?q=' + encodeURIComponent(model) + '&chips=all');
	const row = rowOf(page, id);
	await expect(row).toBeVisible();
	const bounds = () => Promise.all([row.boundingBox(), gridOf(page).boundingBox()]);
	const initial = await bounds();
	await row.getByRole('gridcell').nth(3).click();
	const panel = panelOf(page, id);
	const field = panel.getByRole('textbox', { name: 'Модель', exact: true });
	await expect(field).toHaveValue(model);
	await expect.poll(async () => (await panel.boundingBox())?.x).toBe(720);
	expect(await bounds()).toEqual(initial);
	for (const name of ['Статусы и сроки', 'Файлы', 'Гарантийные случаи', 'История изменений']) {
		await expect(panel.getByRole('region', { name, exact: true })).toBeVisible();
	}
	const position = async (name: string) =>
		(await panel.getByRole('region', { name, exact: true }).boundingBox())!;
	const client = await position('Клиент');
	const repair = await position('Ремонт');
	const device = await position('Устройство');
	const deadlines = await position('Статусы и сроки');
	expect(client.width).toBeGreaterThan(1200);
	expect(repair.width).toBeGreaterThan(400);
	expect(device.x).toBeGreaterThan(repair.x + repair.width);
	expect(deadlines.x).toBeGreaterThan(device.x + device.width);
	expect(Math.abs(repair.y - deadlines.y)).toBeLessThan(1);
	const pattern = panel.getByRole('button', { name: 'Графический ключ', exact: true });
	await pattern.click();
	const grid = page.getByRole('dialog', { name: 'Графический ключ', exact: true });
	for (const point of [1, 2, 3, 6])
		await grid.getByRole('button', { name: 'Точка ' + point, exact: true }).click();
	await page.setViewportSize({ width: 1280, height: 850 });
	await expect.poll(async () => (await panel.boundingBox())?.width).toBe(660);
	await grid.getByRole('button', { name: 'Готово' }).click();
	await expect(pattern).toBeHidden();
	await expect(panel.getByRole('button', { name: 'Сведения об устройстве' })).toBeVisible();
	await page.setViewportSize({ width: 2056, height: 1258 });
	await expect(pattern).toHaveText('Задан, 4 точки');
	const original = await field.elementHandle();
	await field.fill(model + ' 2');
	await panel.getByRole('button', { name: 'Развернуть заказ' }).click();
	await expect.poll(async () => (await panel.boundingBox())?.width).toBe(2056);
	await page.setViewportSize({ width: 1366, height: 850 });
	await panel.getByRole('button', { name: 'Свернуть заказ' }).click();
	await expect.poll(async () => (await panel.boundingBox())?.width).toBe(746);
	await expect(field).toHaveValue(model + ' 2');
	await panel.getByRole('button', { name: 'Разделы' }).click();
	await page.getByRole('menuitem', { name: 'Файлы', exact: true }).click();
	await expect(panel.getByRole('region', { name: 'Файлы', exact: true })).toBeInViewport();
	expect(await field.evaluate((node, initial) => node === initial, original)).toBe(true);
	await expect(page).toHaveURL(/\/orders\?/);
	await panel.getByRole('button', { name: 'Закрыть', exact: true }).first().click();
	await expect(panel).toBeHidden();
	expect((await fetchOrder(request, id)).model).toBe(model + ' 2');
});

test('частые работы для типа устройства есть в панели и при выдаче', async ({ page, request }) => {
	const type = uniq('Плеер');
	const previous = await createOrder(request, { device_type: type });
	await patchOrder(request, previous.id, { work_done: 'Замена аккумулятора' });
	const order = await createOrder(request, { model: uniq('Аппарат'), device_type: type });
	await openPanel(page, order.model, order.id);
	const panel = panelOf(page, order.id);
	await panel.getByRole('button', { name: 'Типовые работы' }).click();
	const frequent = page.getByRole('group', { name: 'Частые', exact: true });
	await expect(frequent.getByRole('button')).toHaveText(['Замена аккумулятора']);
	await page.keyboard.press('Escape');
	await panel.getByRole('button', { name: /^Выдать/ }).click();
	await page.getByRole('button', { name: 'Из справочника' }).click();
	await expect(frequent.getByRole('button')).toHaveText(['Замена аккумулятора']);
});

test('панель повторно читает справочники при новом открытии, но не при смене заказа', async ({
	page,
	request
}) => {
	const model = uniq('Справочники');
	const older = await createOrder(request, { model });
	const newer = await createOrder(request, { model });
	let reads = 0;
	page.on('request', (r) => {
		if (r.url().endsWith('/api/v1/dictionaries/condition/usage')) reads++;
	});
	await openPanel(page, model, newer.id);
	await expect.poll(() => reads).toBe(1);
	await page.keyboard.press('Alt+ArrowDown');
	const panel = panelOf(page, older.id);
	await expect(panel.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	expect(reads).toBe(1);
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
	await rowOf(page, older.id).getByRole('gridcell').nth(3).click();
	await expect(panel).toBeVisible();
	await expect.poll(() => reads).toBe(2);
});

test('из развёрнутого заказа палитра открывает прямую ссылку на другой заказ после сохранения', async ({
	page,
	request
}) => {
	const a = await createOrder(request, { model: uniq('Первый') });
	const b = await createOrder(request, { model: uniq('Второй') });
	await openPanel(page, a.model, a.id);
	const panel = panelOf(page, a.id);
	await panel.getByRole('button', { name: 'Развернуть заказ' }).click();
	const change = uniq('Нет звука');
	await panel.getByRole('textbox', { name: 'Неисправность' }).fill(change);
	const modifier = await mod(page);
	await page.keyboard.press(modifier + '+KeyF');
	const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await palette.getByRole('combobox').fill(String(b.id));
	await expect(palette.getByRole('option').first()).toContainText('№ ' + b.id);
	await page.keyboard.press(modifier + '+Enter');
	await expect(page).toHaveURL(new RegExp('/orders/' + b.id + '$'));
	await expect(panel).toBeHidden();
	await expect(page.getByRole('heading', { name: '№ ' + b.id, level: 1 })).toBeVisible();
	expect((await fetchOrder(request, a.id)).malfunction).toBe(change);
});

test('в развёрнутом заказе фильтр таблицы недоступен для фокуса до сворачивания', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Фокус') });
	await openPanel(page, order.model, order.id);
	const panel = panelOf(page, order.id);
	const filter = page.getByRole('searchbox', { name: 'Фильтр списка' });
	const input = await filter.elementHandle();
	await panel.getByRole('button', { name: 'Развернуть заказ' }).click();
	const collapse = panel.getByRole('button', { name: 'Свернуть заказ' });
	await collapse.focus();
	await input.evaluate((node) => (node as HTMLElement).focus());
	await expect(collapse).toBeFocused();
	await collapse.click();
	await page.keyboard.press('Slash');
	await expect(filter).toBeFocused();
});

test('«Чек-лист» и «Диагностика ПК» выровнены в широкой панели и разделены в узкой', async ({
	page,
	request
}) => {
	const model = uniq('Проверки');
	const { id } = await createOrder(request, { model });
	await openPanel(page, model, id);
	const panel = panelOf(page, id);
	const checklist = panel.getByRole('button', { name: 'Чек-лист', exact: true });
	const diagnostics = panel.getByRole('button', { name: 'Диагностика ПК · заказ № ' + id });
	for (const [width, panelWidth] of [
		[2056, 1336],
		[1440, 820],
		[1280, 660]
	] as const) {
		await page.setViewportSize({ width, height: 900 });
		await expect.poll(async () => (await panel.boundingBox())?.width).toBe(panelWidth);
		const first = (await checklist.boundingBox())!;
		const second = (await diagnostics.boundingBox())!;
		expect(second.height).toBe(first.height);
		if (width === 1280) {
			expect(second.y).toBeGreaterThan(first.y + first.height);
		} else {
			expect(Math.abs(second.y - first.y)).toBeLessThan(1);
		}
	}
});

test('компактная шапка оставляет текущий статус в строке и переносит остальные в меню', async ({
	page,
	request
}) => {
	const model = uniq('Статусы');
	const ready = await statusId(request, 'Готов');
	const { id } = await createOrder(request, {
		model,
		status_id: await statusId(request, 'Диагностика')
	});
	await page.setViewportSize({ width: 1366, height: 768 });
	await openPanel(page, model, id);
	const panel = panelOf(page, id);
	const head = panel.locator('.head').first();
	const status = statusesOf(page, id);
	const more = panel.getByRole('button', { name: /^Ещё \d+$/ });
	const dates = panel.getByRole('button', { name: /Даты и сотрудники/ });
	await page.evaluate(() => document.fonts.ready);
	await expect.poll(async () => (await head.boundingBox())!.height).toBeLessThanOrEqual(80);
	await expect(dates).toBeVisible();
	await expect(panel.getByRole('button', { name: 'Открыть папку заказа' })).toBeVisible();
	await page.setViewportSize({ width: 1280, height: 768 });
	await expect(more).toBeVisible();
	const height = (await head.boundingBox())!.height;
	await more.click();
	const menu = page.getByRole('menu', { name: 'Статус: ещё' });
	await expect(menu).toBeVisible();
	await expect(more).toHaveAccessibleName('Ещё ' + (await menu.getByRole('menuitem').count()));
	await menu.getByRole('menuitem', { name: 'Готов', exact: true }).click();
	await expect(status.getByRole('radio', { name: 'Готов', exact: true })).toBeChecked();
	await expect.poll(async () => (await fetchOrder(request, id)).status_id).toBe(ready);
	expect((await head.boundingBox())!.height).toBe(height);
	await more.click();
	await menu.getByRole('menuitem', { name: 'Выдан', exact: true }).click();
	const issue = page.getByRole('dialog', { name: /^Выдача заказа/ });
	await expect(issue).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(issue).toBeHidden();
	await expect(status.getByRole('radio', { name: 'Готов', exact: true })).toBeChecked();
	await panel.getByRole('button', { name: 'Развернуть заказ' }).click();
	await expect(more).toBeHidden();
	await expect(status.getByRole('radio', { name: 'Выдан', exact: true })).toBeVisible();
	await panel.getByRole('button', { name: 'Свернуть заказ' }).click();
	await expect(more).toBeVisible();
	await expect(status.getByRole('radio', { name: 'Готов', exact: true })).toBeChecked();
});

test('длинное название и сохранение не вытесняют закрытие узкой панели', async ({
	page,
	request
}) => {
	const model = uniq('Модель с длинным названием в заказе');
	await createOrder(request, { model });
	const { id } = await createOrder(request, { model });
	await openPanel(page, model, id);
	const panel = panelOf(page, id);
	await page.setViewportSize({ width: 600, height: 768 });
	const head = panel.locator('.head').first();
	const field = panel.getByRole('textbox', { name: 'Неисправность' });
	await field.fill('Не включается после замены аккумулятора');
	await field.blur();
	await expect(head.getByTitle('Сохранено', { exact: true })).toBeVisible();
	expect(await head.evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
	await expect(head.getByRole('button', { name: 'Закрыть', exact: true })).toBeInViewport({
		ratio: 0.99
	});
});

test.describe('Меню статусов на сенсорном экране', () => {
	test.use({ hasTouch: true, isMobile: true, viewport: { width: 1160, height: 800 } });

	test('у пунктов «Ещё» остаётся место для касания', async ({ page, request }) => {
		const model = uniq('Касание');
		const { id } = await createOrder(request, {
			model,
			status_id: await statusId(request, 'Диагностика')
		});
		await openPanel(page, model, id);
		const more = panelOf(page, id).getByRole('button', { name: /^Ещё \d+$/ });
		await page.setViewportSize({ width: 800, height: 280 });
		await more.tap();
		const menu = page.getByRole('menu', { name: 'Статус: ещё' });
		const item = menu.getByRole('menuitem').first();
		await expect(item).toBeVisible();
		expect((await item.boundingBox())!.height).toBeGreaterThanOrEqual(44);
		await menu.evaluate((el) => (el.scrollTop = el.scrollHeight));
		await expect(menu.getByRole('menuitem').last()).toBeInViewport({ ratio: 0.99 });
	});
});
