import { readFile } from 'node:fs/promises';
import { expect, type Locator, type Page } from '@playwright/test';
import { test } from './support/intake';
import { downloadName } from './support/download';
import {
	createClient,
	createOrder,
	fetchClient,
	patchClient,
	patchOrder,
	uniq,
	uniqPhone
} from './support/api';
import { mod, orderPanel as orderPanelOf } from './support/ui';

// «Клиенты» on the server of 4173 (open mode: every right). The database is shared by every test and
// both browsers: each test names its clients with a unique marker and narrows the list to it.

const gridOf = (page: Page) => page.getByRole('grid', { name: 'Клиенты' });
const rowsOf = (page: Page, text: string) =>
	gridOf(page).getByRole('row').filter({ hasText: text });
const filterOf = (page: Page) => page.getByRole('searchbox', { name: 'Фильтр списка' });
const chip = (page: Page, name: string) =>
	page.getByRole('group', { name: 'Быстрые фильтры' }).getByRole('button', { name });
const panelOf = (page: Page, name: string) => page.getByRole('dialog', { name });
const sheetOf = (page: Page) => page.getByRole('dialog', { name: 'Новый заказ' });
const toastsOf = (page: Page) => page.getByRole('status', { name: 'Уведомления' });

/**
 * The panel is on top: nothing covers its middle. `toBeVisible` does not tell — an order panel opened
 * under the client's panel is "visible" while the screen shows only the client.
 */
async function expectOnTop(panel: Locator) {
	await expect
		.poll(() =>
			panel.evaluate((el) => {
				const r = el.getBoundingClientRect();
				const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
				return hit !== null && el.contains(hit);
			})
		)
		.toBe(true);
}

/** A client name nobody else has, in mixed case: the screen shows it as it is. */
const clientName = () => `Клиентова ${uniq('k')}`;

/** The panel of a client opened through the address, with its fields there. */
async function openPanel(page: Page, id: number, name: string) {
	await page.goto(`/clients?client=${id}`);
	await expect(panelOf(page, name)).toBeVisible();
	await expect(panelOf(page, name).getByRole('textbox', { name: 'ФИО' })).toHaveValue(name);
	return panelOf(page, name);
}

for (const width of [1366, 390]) {
	test(`панель клиента сохраняет действия на месте при прокрутке, ширина ${width}`, async ({
		page,
		request
	}) => {
		await page.setViewportSize({ width, height: 620 });
		const name = clientName();
		const phone = uniqPhone();
		const client = await createClient(request, {
			full_name: name,
			phones: [phone, uniqPhone(), uniqPhone()].map((phone) => ({ phone, note: '' }))
		});
		const order = await createOrder(request, {
			client: { existing: client.id },
			model: uniq('Планшет')
		});
		const panel = await openPanel(page, client.id, name);
		const contacts = panel.getByRole('region', { name: 'Контакты' });
		await expect(contacts.getByRole('textbox', { name: 'Телефон' })).toBeVisible();
		const service = panel.getByRole('region', { name: 'Для сервиса' });
		const source = service.getByRole('combobox', { name: 'Откуда узнали' });
		const discount = service.getByRole('textbox', { name: 'Персональная скидка' });
		await expect(discount).toBeVisible();
		const last = panel
			.getByRole('region', { name: 'Заказы клиента' })
			.getByRole('button', { name: new RegExp(`^№ ${order.id}\\b`) });
		await expect(last).toBeVisible();
		await panel.evaluate(async (el) => {
			await Promise.all(el.getAnimations().map((a) => a.finished));
			await document.fonts.ready;
		});
		const buttons = [
			panel.getByRole('button', { name: 'Открыть папку клиента' }),
			panel.getByRole('button', { name: 'Объединить с…' }),
			panel.getByRole('button', { name: 'Новый заказ' })
		];
		if (width === 390) {
			const call = panel.getByRole('link', { name: 'Позвонить' });
			await expect(call).toHaveAttribute('href', `tel:${phone}`);
			buttons.push(call);
		} else {
			expect(
				Math.abs((await source.boundingBox())!.y - (await discount.boundingBox())!.y)
			).toBeLessThan(1);
		}
		const positions = await Promise.all(
			buttons.map(async (button) => (await button.boundingBox())!.y)
		);
		await last.focus();
		await expect(last).toBeInViewport({ ratio: 0.99 });
		await expect(contacts.getByRole('textbox', { name: 'ФИО' })).not.toBeInViewport();
		for (const [i, button] of buttons.entries()) {
			await expect(button).toBeInViewport({ ratio: 0.99 });
			expect(Math.abs((await button.boundingBox())!.y - positions[i]!)).toBeLessThan(1);
		}
	});
}

test('сведения о скидке доступны по кнопке справки', async ({ page, request }) => {
	const name = clientName();
	const c = await createClient(request, { full_name: name });
	await patchClient(request, c.id, { discount_rule: { percent_bps: 1000 } });
	const panel = await openPanel(page, c.id, name);
	await expect(panel.getByText(/Подставляется в новые заказы/)).toBeHidden();
	await panel.getByRole('button', { name: 'Что такое «Персональная скидка»' }).click();
	const help = page.getByRole('dialog', { name: 'Персональная скидка' });
	await expect(help).toContainText('Подставляется в новые заказы');
	await expect(help).toContainText('Чтобы сменить единицу, очистите поле');
});

test.describe('Карточка клиента на маленьком телефоне', () => {
	test.use({ hasTouch: true, viewport: { width: 320, height: 740 } });
	test('при масштабе 150 % основные действия в одной строке, несколько совпадений свёрнуты', async ({
		page,
		request
	}) => {
		await page.addInitScript(() =>
			localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
		);
		const phones = [{ phone: uniqPhone(), note: '' }];
		const c = await createClient(request, { full_name: clientName(), phones });
		await createClient(request, { full_name: clientName(), phones });
		await createClient(request, { full_name: clientName(), phones });
		const panel = await openPanel(page, c.id, c.full_name);
		const call = panel.getByRole('link', { name: 'Позвонить' });
		const intake = panel.getByRole('button', { name: 'Новый заказ' });
		const merge = panel.getByRole('button', { name: 'Объединить с…' });
		for (const item of [call, merge, intake]) await expect(item).toBeInViewport({ ratio: 0.99 });
		const y = (await call.boundingBox())!.y;
		for (const item of [merge, intake])
			expect(Math.abs((await item.boundingBox())!.y - y)).toBeLessThan(1);
		const matches = panel.getByRole('button', { name: 'Похожие клиенты: 2' });
		await expect(matches).toHaveAttribute('aria-expanded', 'false');
		await matches.tap();
		await expect(panel.getByRole('button', { name: 'Объединить с этим' })).toHaveCount(2);
	});
});

test('the list finds a client by a phone number', async ({ page, request }) => {
	const name = clientName();
	const phone = uniqPhone();
	await createClient(request, { full_name: name, phones: [{ phone, note: '' }] });
	await page.goto('/clients');
	await expect(page.getByRole('heading', { name: 'Клиенты', level: 1 })).toBeAttached();
	await filterOf(page).fill(phone.slice(-7));
	await expect(page).toHaveURL(new RegExp(`q=${phone.slice(-7)}`));
	await expect(rowsOf(page, name)).toHaveCount(1);
	// The header and that client.
	await expect(gridOf(page).getByRole('row')).toHaveCount(2);
	await expect(rowsOf(page, name)).toContainText(
		`+7 911 ${phone.slice(5, 8)}-${phone.slice(8, 10)}-${phone.slice(10)}`
	);
});

test('sorts by the number of orders', async ({ page, request }) => {
	const marker = uniq('s');
	const one = await createOrder(request, { clientName: `Один ${marker}` });
	const two = await createOrder(request, { clientName: `Два ${marker}` });
	await createOrder(request, { client: { existing: two.client_id } });
	await page.goto(`/clients?q=${marker}`);
	const rows = gridOf(page).getByRole('row').filter({ hasText: marker });
	await expect(rows).toHaveCount(2);
	// By default: the last order first, so the one with the second order on top.
	await expect(rows.first()).toContainText(`Два ${marker}`);

	await gridOf(page).getByRole('button', { name: 'Заказы' }).click();
	await expect(page).toHaveURL(/sort=orders&desc=1/);
	await expect(rows.first()).toContainText(`Два ${marker}`);
	await gridOf(page).getByRole('button', { name: 'Заказы' }).click();
	await expect(page).toHaveURL(/sort=orders&desc=0/);
	await expect(rows.first()).toContainText(`Один ${marker}`);
	expect(one.client_id).not.toBe(two.client_id);
});

test('a row opens the panel; closing it takes the client out of the address', async ({
	page,
	request
}) => {
	const name = clientName();
	const c = await createClient(request, { full_name: name });
	await page.goto(`/clients?q=${encodeURIComponent(name)}`);
	await rowsOf(page, name).getByText(name).click();
	await expect(panelOf(page, name)).toBeVisible();
	await expect(page).toHaveURL(new RegExp(`client=${c.id}`));
	await expect(page).toHaveURL(/q=/);
	await page.keyboard.press('Escape');
	await expect(panelOf(page, name)).toBeHidden();
	await expect(page).not.toHaveURL(/client=/);
	await expect(page).toHaveURL(/q=/);
});

test('the panel: the name is saved by itself', async ({ page, request }) => {
	const name = clientName();
	const c = await createClient(request, { full_name: name });
	const panel = await openPanel(page, c.id, name);
	const field = panel.getByRole('textbox', { name: 'ФИО' });
	await field.fill(`${name} Петровна`);
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await expect
		.poll(async () => (await fetchClient(request, c.id)).full_name)
		.toBe(`${name} Петровна`);
	// The list behind shows it too.
	await expect(panelOf(page, `${name} Петровна`)).toBeVisible();
});

test('«＋ номер» with the note «жена»: the client has two phones', async ({ page, request }) => {
	const name = clientName();
	const c = await createClient(request, { full_name: name });
	const panel = await openPanel(page, c.id, name);
	await panel.getByRole('button', { name: '＋ номер' }).click();
	const second = panel.getByRole('textbox', { name: 'Номер 2' });
	await expect(second).toBeFocused();
	const phone = uniqPhone();
	await second.fill(phone);
	await panel.getByRole('textbox', { name: 'Пометка 2' }).fill('жена');
	await expect
		.poll(async () => (await fetchClient(request, c.id)).phones)
		.toEqual([c.phones[0], { phone: phone.replace(/\D/g, ''), country: 'RU', note: 'жена' }]);
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
});

test('«Сделать основным» puts the second number first', async ({ page, request }) => {
	const name = clientName();
	const first = uniqPhone();
	const second = uniqPhone();
	const c = await createClient(request, {
		full_name: name,
		phones: [
			{ phone: first, note: '' },
			{ phone: second, note: 'раб' }
		]
	});
	const panel = await openPanel(page, c.id, name);
	const call = panel.getByRole('link', { name: /^\+7/ });
	await expect(call).toHaveAttribute('href', `tel:${first}`);
	await panel.getByRole('button', { name: 'Сделать основным' }).click();
	await expect(call).toHaveAttribute('href', `tel:${second}`);
	await expect
		.poll(async () => (await fetchClient(request, c.id)).phones.map((p) => p.phone))
		.toEqual([second, first].map((p) => p.replace(/\D/g, '')));
	await expect(panel.getByRole('textbox', { name: 'Пометка', exact: true })).toHaveValue('раб');

	// A number taken away goes at once.
	await panel.getByRole('button', { name: 'Убрать номер 2' }).click();
	await expect
		.poll(async () => (await fetchClient(request, c.id)).phones.map((p) => p.phone))
		.toEqual([second.replace(/\D/g, '')]);
});

test('a number erased with Backspace is not saved in pieces; a new whole number is', async ({
	page,
	request
}) => {
	await page.clock.install();
	const name = clientName();
	const first = uniqPhone();
	const second = uniqPhone();
	const c = await createClient(request, {
		full_name: name,
		phones: [
			{ phone: first, note: '' },
			{ phone: second, note: 'раб' }
		]
	});
	const sent: string[][] = [];
	page.on('request', (r) => {
		if (r.method() === 'PATCH' && r.url().includes(`/api/v1/clients/${c.id}`)) {
			const body = r.postDataJSON() as { phones?: { phone: string }[] };
			if (body.phones) sent.push(body.phones.map((p) => p.phone));
		}
	});
	const panel = await openPanel(page, c.id, name);
	const number = panel.getByRole('textbox', { name: 'Номер 2' });
	await number.click();
	// The caret after the last digit (End does not move it in WebKit on macOS), then Backspace to empty.
	await number.evaluate((el: HTMLInputElement) =>
		el.setSelectionRange(el.value.length, el.value.length)
	);
	for (let i = 0; i < 20; i++) await page.keyboard.press('Backspace');
	await expect(number).toHaveValue('');
	// Longer than a save waits: nothing of the erased number reaches the server.
	await page.clock.fastForward(30_000);
	await page.waitForTimeout(300);
	expect((await fetchClient(request, c.id)).phones.map((p) => p.phone)).toEqual(
		[first, second].map((p) => p.replace(/\D/g, ''))
	);
	await page.keyboard.press('Tab');
	await expect(number).toHaveValue(
		`911 ${second.slice(5, 8)}-${second.slice(8, 10)}-${second.slice(10)}`
	);

	const other = uniqPhone();
	await number.fill(other);
	await page.clock.fastForward(30_000);
	expect(sent).toEqual([]);
	await number.press('Tab');
	await expect
		.poll(async () => (await fetchClient(request, c.id)).phones.map((p) => p.phone))
		.toEqual([first, other].map((p) => p.replace(/\D/g, '')));
	for (const list of sent) for (const phone of list) expect(phone.length).toBeGreaterThanOrEqual(5);
});

test('leaving the client by the menu waits for the save; a failed one keeps the client open', async ({
	page,
	request
}) => {
	const name = clientName();
	const c = await createClient(request, { full_name: name });
	const panel = await openPanel(page, c.id, name);
	const patches = (url: URL) => url.pathname === `/api/v1/clients/${c.id}`;
	await page.route(patches, (route) =>
		route.request().method() === 'PATCH' ? route.abort() : route.fallback()
	);
	await panel.getByRole('textbox', { name: 'ФИО' }).fill(`${name} Петровна`);
	const orders = page.getByRole('navigation', { name: 'Разделы' }).getByRole('link', {
		name: 'Заказы'
	});
	await orders.click();
	await expect(panel.getByText('Не сохранено')).toBeVisible();
	await expect(page).toHaveURL(new RegExp(`/clients\\?client=${c.id}$`));
	await expect(toastsOf(page)).toContainText(`Изменения клиента «${name}» не сохранены`);

	await page.unroute(patches);
	await panel.getByRole('button', { name: 'Повторить' }).click();
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await orders.click();
	await expect(page).toHaveURL(/\/orders$/);
	expect((await fetchClient(request, c.id)).full_name).toBe(`${name} Петровна`);
});

async function openListedOrder(panel: Locator, id: number) {
	const list = panel.getByRole('list', { name: 'Заказы клиента' });
	const row = list.getByRole('button', { name: new RegExp(`^№ ${id}(?!\\d)`) });
	if ((await row.getAttribute('aria-expanded')) !== 'true') await row.click();
	await expect(row).toHaveAttribute('aria-expanded', 'true');
	await list.getByRole('button', { name: 'Открыть заказ' }).click();
}

test('после удаления заказа из клиента обновляются его история и счётчик в списке', async ({
	page,
	request
}) => {
	const name = clientName();
	const order = await createOrder(request, { clientName: name });
	await page.goto(`/clients?q=${encodeURIComponent(name)}`);
	const row = rowsOf(page, name);
	await expect(row.getByRole('gridcell', { name: '1', exact: true })).toBeVisible();
	await row.getByText(name).click();
	const client = panelOf(page, name);
	await openListedOrder(client, order.id);
	const panel = orderPanelOf(page, order.id);
	await panel.getByRole('button', { name: 'Удалить', exact: true }).click();
	const confirmation = page.getByRole('dialog', { name: `Удалить заказ № ${order.id}?` });
	await confirmation.getByRole('button', { name: 'Удалить заказ' }).click();
	await expect(panel).toBeHidden();
	await expect(client.getByRole('region', { name: 'Заказы клиента' })).toContainText(
		'Заказов пока нет'
	);
	await page.keyboard.press('Escape');
	await expect(client).toBeHidden();
	await expect(row.getByRole('gridcell', { name: '0', exact: true })).toBeVisible();
});

test('an order of the client opens its panel with «← к клиенту», and that leads back', async ({
	page,
	request
}) => {
	const name = clientName();
	const o = await createOrder(request, { clientName: name, model: uniq('M') });
	const panel = await openPanel(page, o.client_id, name);
	await openListedOrder(panel, o.id);
	const order = orderPanelOf(page, o.id);
	// Ссылка появляется ещё при загрузке, когда панель выезжает поверх клиента.
	await expect(order.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	await order.evaluate(async (el) => {
		await Promise.all(el.getAnimations().map((a) => a.finished));
	});
	await expectOnTop(order);
	await order.getByRole('link', { name: '← к клиенту' }).click();
	await expect(order).toBeHidden();
	await expect(panelOf(page, name)).toBeVisible();
	await expect(page).toHaveURL(new RegExp(`/clients\\?client=${o.client_id}$`));
});

// MyWork 2 did not open an order clicked in the client's list of earlier orders: here every way to
// the client's panel ends in an order panel, for the older order as well as the newer one.
test('earlier orders open from the client panel reached by Ctrl F and by «открыть»', async ({
	page,
	request
}) => {
	const name = clientName();
	const older = await createOrder(request, { clientName: name, model: uniq('M') });
	const newer = await createOrder(request, {
		client: { existing: older.client_id },
		model: uniq('M')
	});

	// Ctrl F: the client, then the older order of their list.
	await page.goto('/orders?chips=all');
	await expect(page.getByRole('grid', { name: 'Заказы' })).toBeVisible();
	await page.keyboard.press(`${await mod(page)}+KeyF`);
	const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await palette.getByRole('combobox').fill(name);
	await palette.getByRole('option', { name: new RegExp(`^${name}`) }).click();
	await expect(panelOf(page, name)).toBeVisible();
	await openListedOrder(panelOf(page, name), older.id);
	await expect(orderPanelOf(page, older.id)).toBeVisible();
	await expectOnTop(orderPanelOf(page, older.id));

	// «открыть» at the client of that order: their panel again, and the newer order opens from it.
	await orderPanelOf(page, older.id).getByRole('link', { name: 'открыть' }).click();
	await expect(orderPanelOf(page, older.id)).toBeHidden();
	await expect(panelOf(page, name)).toBeVisible();
	await openListedOrder(panelOf(page, name), newer.id);
	await expect(orderPanelOf(page, newer.id)).toBeVisible();
	await expectOnTop(orderPanelOf(page, newer.id));

	// «← к клиенту», and the older one opens once more.
	await orderPanelOf(page, newer.id).getByRole('link', { name: '← к клиенту' }).click();
	await expect(orderPanelOf(page, newer.id)).toBeHidden();
	await openListedOrder(panelOf(page, name), older.id);
	await expect(orderPanelOf(page, older.id)).toBeVisible();
	await expectOnTop(orderPanelOf(page, older.id));
});

test('при наведении видна сводка, клик убирает её и раскрывает заказ в списке', async ({
	page,
	request
}) => {
	const name = clientName();
	const o = await createOrder(request, { clientName: name, model: uniq('M') });
	await patchOrder(request, o.id, { final_price: 250000, discount: 20000 });
	const panel = await openPanel(page, o.client_id, name);
	const row = panel
		.getByRole('list', { name: 'Заказы клиента' })
		.getByRole('button', { name: new RegExp(`^№ ${o.id}\\b`) });
	const preview = page.getByRole('group', { name: `Сводка заказа № ${o.id}` });
	await row.hover();
	await expect(preview).toBeVisible();
	await expect(preview).toContainText(o.model);
	await expect(preview).toContainText(o.malfunction);
	await expect(preview.getByText('200 ₽', { exact: true })).toBeVisible();
	await expect(preview.getByText('2 300 ₽', { exact: true })).toBeVisible();
	await expect(row).toHaveAttribute('aria-expanded', 'false');
	await row.click();
	await expect(preview).toBeHidden();
	await expect(row).toHaveAttribute('aria-expanded', 'true');
	await expect(panel.getByRole('button', { name: 'Открыть заказ' })).toBeVisible();
	await row.click();
	await page.mouse.move(0, 0);
	await row.hover();
	await expect(preview).toBeVisible();
	await page.mouse.move(0, 0);
	await expect(preview).toBeHidden();
});

test('строка заказа раскрывает работы и суммы без перехода и сворачивается повторным нажатием', async ({
	page,
	request
}) => {
	await page.clock.install();
	const name = clientName();
	const done = uniq('Замена разъёма');
	const o = await createOrder(request, {
		clientName: name,
		model: uniq('M'),
		malfunction: 'Не включается\nНе заряжается'
	});
	await patchOrder(request, o.id, {
		final_price: 250000,
		discount: 20000,
		work_done: done,
		warranty: '60 дней'
	});
	const panel = await openPanel(page, o.client_id, name);
	const list = panel.getByRole('list', { name: 'Заказы клиента' });
	const row = list.getByRole('button', { name: new RegExp(`^№ ${o.id}(?!\\d)`) });
	await expect(row).toHaveAttribute('aria-expanded', 'false');
	await row.click();
	await expect(orderPanelOf(page, o.id)).toBeHidden();
	await expect(row).toHaveAttribute('aria-expanded', 'true');
	await expect(list.getByText(done)).toBeVisible();
	await expect(list.getByText('60 дней')).toBeVisible();
	await expect(list.getByText('Не включается Не заряжается')).toBeVisible();
	await expect(list.getByText('200 ₽', { exact: true })).toBeVisible();
	await expect(list.getByText('2 300 ₽', { exact: true })).toBeVisible();
	await expect(list.getByRole('button', { name: 'Открыть заказ' })).toBeInViewport();
	// После быстрого нажатия не должна всплыть подсказка, у которой ещё шла задержка.
	await page.clock.fastForward(30_000);
	await page.waitForTimeout(300);
	await expect(page.getByRole('group', { name: `Сводка заказа № ${o.id}` })).toBeHidden();
	await expect(page).toHaveURL(new RegExp(`/clients\\?client=${o.client_id}$`));
	await row.click();
	await expect(row).toHaveAttribute('aria-expanded', 'false');
	await expect(list.getByText(done)).toBeHidden();
});

test('«Новый заказ» opens the intake with this client', async ({ page, request }) => {
	const name = clientName();
	const c = await createClient(request, { full_name: name });
	const panel = await openPanel(page, c.id, name);
	await panel.getByRole('button', { name: 'Новый заказ' }).click();
	await expect(sheetOf(page)).toBeVisible();
	await expect(sheetOf(page).getByRole('region', { name: 'Клиент заказа' })).toContainText(name);
});

test('правка из приёма обновляет уже открытую карточку клиента даже после отмены заказа', async ({
	page,
	request
}) => {
	const name = clientName();
	const c = await createClient(request, { full_name: name });
	const updated = name + ' Петровна';
	const panel = await openPanel(page, c.id, name);
	await panel.getByRole('button', { name: 'Новый заказ' }).click();
	await sheetOf(page)
		.getByRole('button', { name: /Изменить данные клиента/ })
		.click();
	const card = page.getByRole('dialog', { name: 'Изменить данные клиента' });
	await card.getByRole('textbox', { name: 'ФИО' }).fill(updated);
	await page.keyboard.press('Escape');
	await expect(card).toBeHidden();
	await expect(sheetOf(page)).toContainText(updated);
	await sheetOf(page).getByRole('button', { name: 'Отмена', exact: true }).click();
	await expect(panelOf(page, updated).getByRole('textbox', { name: 'ФИО' })).toHaveValue(updated);
	expect((await fetchClient(request, c.id)).full_name).toBe(updated);
});

test('при одновременной правке ФИО приём ждёт решения и сохраняет данные коллеги', async ({
	page,
	request
}) => {
	const name = clientName();
	const client = await createClient(request, { full_name: name });
	const panel = await openPanel(page, client.id, name);
	await panel.getByRole('button', { name: 'Новый заказ' }).click();
	const edit = sheetOf(page).getByRole('button', { name: /Изменить данные клиента/ });
	await edit.click();
	const card = page.getByRole('dialog', { name: 'Изменить данные клиента' });
	const field = card.getByRole('textbox', { name: 'ФИО' });
	await expect(field).toHaveValue(name);
	const other = clientName();
	await patchClient(request, client.id, { full_name: other, address: 'Новый адрес' });
	await field.fill(clientName());
	const back = card.getByRole('button', { name: 'Вернуться к приёму' });
	await back.click();
	await expect(card.getByText(other, { exact: false })).toBeVisible();
	await card.getByRole('button', { name: 'Взять новое' }).click();
	await back.click();
	await expect(card).toBeHidden();
	await expect(edit).toContainText(other);
	await expect(sheetOf(page)).toContainText('Новый адрес');
	expect((await fetchClient(request, client.id)).full_name).toBe(other);
});

test('«Новый заказ» replaces a draft already accepted: this client, an empty device', async ({
	page,
	request
}) => {
	// A draft whose «Принять» went and was changed afterwards: it stays, marked «уже принят».
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const sheet = sheetOf(page);
	await expect(sheet.getByRole('combobox', { name: 'Телефон', exact: true })).toBeFocused();
	await sheet.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	for (const [label, value] of [
		[/^Тип устройства/, 'Телефон'],
		[/^Бренд/, 'Тест'],
		[/^Модель/, 'Модель 1']
	] as const) {
		const box = sheet.getByRole('combobox', { name: label });
		await box.click();
		await box.fill(value);
	}
	const malfunction = sheet.getByRole('textbox', { name: /^Неисправность/ });
	await malfunction.click();
	await expect(sheet.getByRole('combobox', { expanded: true })).toHaveCount(0);
	const marker = uniq('Не включается');
	await malfunction.fill(marker);
	let letGo: () => void = () => {};
	const held = new Promise<void>((resolve) => (letGo = resolve));
	await page.route('**/api/v1/orders', async (route) => {
		if (route.request().method() !== 'POST') return route.fallback();
		await held;
		await route.fallback();
	});
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheet.getByText('Принимаю…')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(sheet).toBeHidden();
	await page.keyboard.press('n');
	await sheet.getByRole('textbox', { name: 'Комментарий (только для сервиса)' }).fill('Позже');
	await page.keyboard.press('Escape');
	await expect(sheet).toBeHidden();
	letGo();
	await expect(toastsOf(page).getByText(/^Принят № \d+$/)).toBeVisible();
	await page.keyboard.press('n');
	await expect(sheet.getByText(/^Заказ № \d+ уже принят\./)).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(sheet).toBeHidden();
	await page.unroute('**/api/v1/orders');

	const name = clientName();
	const c = await createClient(request, { full_name: name });
	const panel = await openPanel(page, c.id, name);
	await panel.getByRole('button', { name: 'Новый заказ' }).click();
	await expect(sheet).toBeVisible();
	await expect(sheet.getByRole('region', { name: 'Клиент заказа' })).toContainText(name);
	await expect(malfunction).toHaveValue('');
	await expect(sheet.getByRole('combobox', { name: /^Модель/ })).toHaveValue('');
	await expect(sheet.getByText(/уже принят/)).toHaveCount(0);
});

test('«Похожие» shows clients with a twin; the panel offers the twin', async ({
	page,
	request
}) => {
	const marker = uniq('p');
	const phone = uniqPhone();
	const a = await createClient(request, {
		full_name: `Похожая ${marker}`,
		phones: [{ phone, note: '' }]
	});
	const b = await createClient(request, {
		full_name: `Двойник ${marker}`,
		phones: [{ phone, note: 'раб' }]
	});
	await page.goto(`/clients?q=${marker}`);
	await expect(chip(page, 'Все')).toHaveAttribute('aria-pressed', 'true');
	await chip(page, 'Похожие').click();
	await expect(page).toHaveURL(/dup=1/);
	await expect(gridOf(page).getByRole('row').filter({ hasText: marker })).toHaveCount(2);

	const panel = await openPanel(page, a.id, `Похожая ${marker}`);
	await expect(panel.getByText('Похожие клиенты: 1')).toBeVisible();
	await panel.getByRole('button', { name: new RegExp(`^Двойник ${marker}`) }).click();
	await expect(panelOf(page, `Двойник ${marker}`)).toBeVisible();
	await expect(page).toHaveURL(new RegExp(`client=${b.id}`));
});

test('«Клиенты» is in the menu; a client of an order and of Ctrl F opens there', async ({
	page,
	request
}) => {
	const name = clientName();
	const o = await createOrder(request, { clientName: name, model: uniq('M') });
	await page.goto('/orders');
	await page
		.getByRole('navigation', { name: 'Разделы' })
		.getByRole('link', { name: 'Клиенты' })
		.click();
	await expect(page).toHaveURL(/\/clients$/);
	await expect(gridOf(page)).toBeVisible();

	// Ctrl F: a client opens on «Клиенты».
	await page.goto('/orders?chips=all');
	await expect(page.getByRole('grid', { name: 'Заказы' })).toBeVisible();
	await page.keyboard.press(`${await mod(page)}+KeyF`);
	const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await palette.getByRole('combobox').fill(name);
	await palette.getByRole('option', { name: new RegExp(`^${name}`) }).click();
	await expect(page).toHaveURL(new RegExp(`/clients\\?client=${o.client_id}$`));
	await expect(panelOf(page, name)).toBeVisible();
	await page.keyboard.press('Escape');

	// «открыть» at the client of the order panel.
	await page.goto(`/orders?q=${encodeURIComponent(name)}&chips=all`);
	await page
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(o.id), exact: true }) })
		.getByRole('gridcell')
		.nth(3)
		.click();
	await orderPanelOf(page, o.id).getByRole('link', { name: 'открыть' }).click();
	await expect(page).toHaveURL(new RegExp(`/clients\\?client=${o.client_id}$`));
	await expect(orderPanelOf(page, o.id)).toBeHidden();
	await expect(panelOf(page, name)).toBeVisible();
});

test.describe('on a phone', () => {
	test.use({ viewport: { width: 390, height: 844 } });

	test('the list is cards; a card opens the client on the whole screen', async ({
		page,
		request
	}) => {
		const name = clientName();
		const o = await createOrder(request, { clientName: name });
		await page.goto(`/clients?q=${encodeURIComponent(name)}`);
		await expect(gridOf(page)).toHaveCount(0);
		const card = page.getByRole('button', { name: new RegExp(`^${name}`) });
		await expect(card).toBeVisible();
		await expect(card).toContainText('1 заказ');
		await expect(
			page
				.getByRole('navigation', { name: 'Основная навигация' })
				.getByRole('link', { name: 'Клиенты' })
		).toHaveAttribute('aria-current', 'page');
		await card.click();
		await expect(panelOf(page, name)).toBeVisible();
		await expect(page).toHaveURL(new RegExp(`client=${o.client_id}`));
	});

	test('на телефоне видна сумма, по нажатию доступны скидка и подробности заказа', async ({
		page,
		request
	}) => {
		const name = clientName();
		const o = await createOrder(request, { clientName: name, model: uniq('M') });
		await patchOrder(request, o.id, { final_price: 250000, discount: 20000 });
		const panel = await openPanel(page, o.client_id, name);
		const row = panel
			.getByRole('list', { name: 'Заказы клиента' })
			.getByRole('button', { name: new RegExp(`^№ ${o.id}(?!\\d)`) });
		await expect(row.getByText('2 300 ₽', { exact: true })).toBeVisible();
		await row.click();
		await expect(row).toHaveAttribute('aria-expanded', 'true');
		await expect(panel.getByText('200 ₽', { exact: true })).toBeVisible();
		await expect(panel.getByRole('button', { name: 'Открыть заказ' })).toBeInViewport();
		await expect(orderPanelOf(page, o.id)).toBeHidden();
	});

	test('an earlier order opens from the client on the whole screen, and «← к клиенту» returns', async ({
		page,
		request
	}) => {
		const name = clientName();
		const older = await createOrder(request, { clientName: name, model: uniq('M') });
		await createOrder(request, { client: { existing: older.client_id }, model: uniq('M') });
		// As the program starts: on «Заказы», then «Клиенты» of the bottom navigation.
		await page.goto('/orders');
		await page
			.getByRole('navigation', { name: 'Основная навигация' })
			.getByRole('link', { name: 'Клиенты' })
			.click();
		await filterOf(page).fill(name);
		await page.getByRole('button', { name: new RegExp(`^${name}`) }).click();
		await expect(panelOf(page, name)).toBeVisible();
		await openListedOrder(panelOf(page, name), older.id);
		await expect(orderPanelOf(page, older.id)).toBeVisible();
		await expectOnTop(orderPanelOf(page, older.id));
		await orderPanelOf(page, older.id).getByRole('link', { name: '← к клиенту' }).click();
		await expect(orderPanelOf(page, older.id)).toBeHidden();
		await expect(panelOf(page, name)).toBeVisible();
	});
});

// A tablet, or a touch laptop in tablet mode: as wide as a computer, and no hover to open the brief.
test.describe('on a touch screen as wide as a computer', () => {
	test.use({ hasTouch: true });

	test('an earlier order shows its total under the device: no hover opens its brief', async ({
		page,
		request
	}) => {
		const name = clientName();
		const o = await createOrder(request, { clientName: name, model: uniq('M') });
		await patchOrder(request, o.id, { final_price: 250000 });
		const panel = await openPanel(page, o.client_id, name);
		await expect(page.locator('html')).not.toHaveAttribute('data-width', 'xs');
		expect(await page.evaluate(() => matchMedia('(hover: none)').matches)).toBe(true);
		const row = panel
			.getByRole('list', { name: 'Заказы клиента' })
			.getByRole('button', { name: new RegExp(`^№ ${o.id}(?!\\d)`) });
		await expect(row.getByText('2 500 ₽', { exact: true })).toBeVisible();
	});
});

test('a client that is gone says so, with no «Повторить»', async ({ page }) => {
	await page.goto('/clients?client=987654321');
	const panel = page.getByRole('dialog');
	await expect(panel.getByText('Клиент удалён или объединён')).toBeVisible();
	await expect(panel.getByRole('button', { name: 'Повторить' })).toHaveCount(0);
});

test('a client merged into another says so at its old address', async ({ page, request }) => {
	const phone = uniqPhone();
	const a = await createClient(request, { full_name: clientName(), phones: [{ phone, note: '' }] });
	const b = await createClient(request, { full_name: clientName(), phones: [{ phone, note: '' }] });
	const response = await request.post('/api/v1/clients/merge', {
		data: {
			target_id: a.id,
			target_version: a.version,
			sources: [{ id: b.id, version: b.version }],
			full_name: a.full_name,
			address: '',
			note: '',
			source: '',
			blacklisted: false
		}
	});
	expect(response.ok()).toBe(true);
	await page.goto(`/clients?client=${b.id}`);
	const panel = page.getByRole('dialog');
	await expect(panel).toContainText(a.full_name);
	await panel.getByRole('button', { name: 'Перейти к клиенту' }).click();
	await expect(page).toHaveURL(new RegExp(`[?&]client=${a.id}(?:&|$)`));
	await expect(panel.getByRole('textbox', { name: 'ФИО' })).toHaveValue(a.full_name);
	await expect(panel.getByRole('button', { name: 'Повторить' })).toHaveCount(0);
});

test('the panel does not show the client before while the next one loads', async ({
	page,
	request
}) => {
	const marker = uniq('s');
	const first = `Первая ${marker}`;
	const second = `Вторая ${marker}`;
	await createClient(request, { full_name: first });
	const b = await createClient(request, { full_name: second });
	await page.goto(`/clients?q=${marker}`);
	await rowsOf(page, first).getByText(first).click();
	await expect(panelOf(page, first).getByRole('textbox', { name: 'ФИО' })).toHaveValue(first);
	let release: () => void = () => {};
	const gate = new Promise<void>((resolve) => (release = resolve));
	await page.route(`**/api/v1/clients/${b.id}`, async (route) => {
		await gate;
		await route.fallback();
	});
	await rowsOf(page, second).getByText(second).click();
	await expect(page).toHaveURL(new RegExp(`client=${b.id}`));
	// Loading: no field of the first client is on screen.
	await expect(page.getByRole('dialog').locator('[aria-busy="true"]')).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'ФИО' })).toHaveCount(0);
	release();
	await expect(panelOf(page, second).getByRole('textbox', { name: 'ФИО' })).toHaveValue(second);
});

test('an order accepted counts in its client row without reading the list again', async ({
	page,
	request
}) => {
	const name = clientName();
	await createClient(request, { full_name: name });
	await page.goto(`/clients?q=${encodeURIComponent(name)}`);
	await expect(rowsOf(page, name)).toHaveCount(1);
	const headers = await gridOf(page).getByRole('columnheader').allInnerTexts();
	const column = headers.findIndex((h) => /Заказы/.test(h));
	expect(column).toBeGreaterThan(-1);
	const cell = rowsOf(page, name).getByRole('gridcell').nth(column);
	await expect(cell).toHaveText('0');
	await rowsOf(page, name).getByText(name).click();
	await panelOf(page, name).getByRole('button', { name: 'Новый заказ' }).click();
	const sheet = sheetOf(page);
	for (const [label, value] of [
		[/^Тип устройства/, 'Телефон'],
		[/^Бренд/, 'Тест'],
		[/^Модель/, 'Модель 1']
	] as const) {
		const box = sheet.getByRole('combobox', { name: label });
		await box.click();
		await box.fill(value);
	}
	const malfunction = sheet.getByRole('textbox', { name: /^Неисправность/ });
	await malfunction.click();
	await malfunction.fill(uniq('Не включается'));
	const lists: string[] = [];
	page.on('request', (r) => {
		if (new URL(r.url()).pathname === '/api/v1/clients') lists.push(r.url());
	});
	await sheet.getByRole('button', { name: /^Принять/ }).click();
	await expect(toastsOf(page).getByText(/^Принят № \d+$/)).toBeVisible();
	await expect(cell).toHaveText('1');
	expect(lists).toEqual([]);
});

test('новый клиент появляется после приёма в открытом списке по фильтру', async ({ page }) => {
	const name = clientName();
	await page.goto(`/clients?q=${encodeURIComponent(name)}`);
	await expect(filterOf(page)).toHaveValue(name);
	await page.keyboard.press('n');
	const sheet = sheetOf(page);
	await sheet.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	await sheet.getByRole('combobox', { name: 'ФИО', exact: true }).fill(name);
	await sheet.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
	await sheet.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
	await sheet.getByRole('combobox', { name: /^Модель/ }).fill(uniq('Модель'));
	await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Не заряжается');
	const limits: string[] = [];
	page.on('request', (r) => {
		const url = new URL(r.url());
		if (url.pathname === '/api/v1/clients') limits.push(url.searchParams.get('limit') ?? '');
	});
	await sheet.getByRole('button', { name: /^Принять/ }).click();
	await expect(sheet).toBeHidden();
	await expect(rowsOf(page, name)).toHaveCount(1);
	expect(limits).toEqual(['1']);
});

test('папка клиента открывает отдельную папку каждого заказа, загрузки в корень нет', async ({
	page,
	request
}) => {
	const name = clientName();
	const first = await createOrder(request, { clientName: name });
	const next = await createOrder(request, { client: { existing: first.client_id } });
	const panel = await openPanel(page, first.client_id, name);
	await expect(panel.getByRole('button', { name: 'Добавить файл' })).toHaveCount(0);
	await panel.getByRole('button', { name: 'Открыть папку клиента' }).click();
	const folders = page.getByRole('dialog', { name: `Папка клиента № ${first.client_id}` });
	await folders.getByRole('button', { name: `Заказ № ${first.id}`, exact: true }).click();
	const files = page.getByRole('dialog', { name: `Файлы заказа № ${first.id}` });
	const picker = page.waitForEvent('filechooser');
	await files.getByRole('button', { name: 'Добавить файл' }).click();
	const flash = {
		name: 'прошивка.bin',
		mimeType: 'application/octet-stream',
		buffer: Buffer.from([1, 2, 255, 0])
	};
	await (await picker).setFiles([flash, { ...flash, name: 'схема.brd' }]);
	await expect(files.getByRole('listitem')).toHaveCount(2);
	await files.getByRole('button', { name: 'Все заказы клиента' }).click();
	await folders.getByRole('button', { name: `Заказ № ${next.id}`, exact: true }).click();
	await expect(
		page.getByRole('dialog', { name: `Файлы заказа № ${next.id}` }).getByText('Файлов нет')
	).toBeVisible();
	expect(
		await (await request.get(`/api/v1/clients/${first.client_id}/attachments`)).json()
	).toEqual([]);
});

test('скачивание общего вложения клиента сохраняет имя и исходные байты', async ({
	page,
	request
}) => {
	const name = clientName();
	const client = await createClient(request, { full_name: name });
	const filename = 'схема платы.bin';
	const bytes = Buffer.from([0, 9, 127, 128, 255]);
	const response = await request.post(`/api/v1/clients/${client.id}/attachments`, {
		params: { name: filename },
		headers: { 'Content-Type': 'application/octet-stream' },
		data: bytes
	});
	expect(response.status()).toBe(201);

	const panel = await openPanel(page, client.id, name);
	const saving = page.waitForEvent('download');
	await panel.getByRole('button', { name: `Скачать: ${filename}` }).click();
	const file = await saving;
	expect(downloadName(file)).toBe(filename);
	expect(await readFile(await file.path())).toEqual(bytes);
});
