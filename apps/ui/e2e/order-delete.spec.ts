import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import type { CurrentUser } from '$api/CurrentUser';
import type { StockItem } from '$api/StockItem';
import { createOrder, fetchOrder, patchOrder, uniq } from './support/api';

const confirmation = (page: Page, id: number) =>
	page.getByRole('dialog', { name: `Удалить заказ № ${id}?` });

async function writeOffConnector(request: APIRequestContext, id: number) {
	const created = await request.post('/api/v1/stock', {
		data: { name: uniq('Разъём'), quantity: 2, price: 65_000 }
	});
	await expect(created).toBeOK();
	const item: StockItem = await created.json();
	await expect(
		await request.post(`/api/v1/orders/${id}/parts`, {
			data: { stock_item_id: item.id, quantity: 1, request_key: uniq('part') }
		})
	).toBeOK();
	return item;
}

async function selectOrders(page: Page, model: string, ids: number[]) {
	await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=all`);
	const grid = page.getByRole('grid', { name: 'Заказы' });
	for (const id of ids)
		await expect(grid.getByRole('gridcell', { name: String(id), exact: true })).toBeVisible();
	await grid.getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
	const bar = page.getByRole('region', { name: 'Выбранные строки' });
	await expect(bar).toContainText(`Выбрано ${ids.length}`);
	return bar;
}

test('карточка сохраняет правки, предупреждает об оплате и списании, после изменения требует нового решения', async ({
	page,
	request
}) => {
	const model = uniq('Планшет');
	const clientName = uniq('Тестов Андрей');
	const order = await createOrder(request, { model, clientName, prepayment: 50_000 });
	const item = await writeOffConnector(request, order.id);
	await page.goto(`/orders/${order.id}`);
	const remove = page.getByRole('main').getByRole('button', { name: 'Удалить', exact: true });
	await page.getByRole('textbox', { name: 'Неисправность' }).fill('Не заряжается');
	await remove.click();
	const dialog = confirmation(page, order.id);
	await expect(dialog).toContainText(`Тест ${model} · ${clientName}`);
	await expect(dialog).toContainText('Предоплата 500 ₽');
	await expect(dialog).toContainText(`${item.name} (1 шт.)`);
	expect((await fetchOrder(request, order.id)).malfunction).toBe('Не заряжается');
	await dialog.getByRole('button', { name: 'Отмена' }).click();
	await expect(dialog).toBeHidden();
	expect((await fetchOrder(request, order.id)).deleted_at).toBeNull();
	await remove.click();
	const confirm = dialog.getByRole('button', { name: 'Удалить заказ' });
	await expect(confirm).toBeEnabled();
	const changed = await patchOrder(request, order.id, { model: uniq('Обновлено') });
	await confirm.click();
	await expect(dialog.getByRole('alert')).toContainText(/изменил/);
	await expect(confirm).toBeDisabled();
	expect((await fetchOrder(request, order.id)).deleted_at).toBeNull();
	await dialog.getByRole('button', { name: 'Отмена' }).click();
	await remove.click();
	await expect(dialog).toContainText(changed.model);
	await confirm.click();
	await expect(page).toHaveURL(/\/orders(?:\?|$)/);
	expect((await fetchOrder(request, order.id)).deleted_at).not.toBeNull();
	const stock: StockItem = await (await request.get(`/api/v1/stock/${item.id}`)).json();
	expect(stock.quantity).toBe(1);
});

test('списание между подтверждением и обработкой DELETE требует нового подтверждения', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Списание') });
	const created = await request.post('/api/v1/stock', {
		data: { name: uniq('Шлейф'), quantity: 3, price: 20_000 }
	});
	await expect(created).toBeOK();
	const item: StockItem = await created.json();
	const path = `/api/v1/orders/${order.id}`;
	const addPart = async (quantity: number) => {
		await expect(
			await request.post(`${path}/parts`, {
				data: { stock_item_id: item.id, quantity, request_key: uniq('part') }
			})
		).toBeOK();
	};
	await addPart(1);
	await page.goto(`/orders/${order.id}`);
	const remove = page.getByRole('main').getByRole('button', { name: 'Удалить', exact: true });
	await remove.click();
	const dialog = confirmation(page, order.id);
	await expect(dialog).toContainText(`${item.name} (1 шт.)`);
	const confirm = dialog.getByRole('button', { name: 'Удалить заказ' });
	// Второй мастер списывает детали уже после последнего чтения в интерфейсе.
	await page.route(
		(url) => url.pathname === path && url.searchParams.has('version'),
		async (route) => {
			expect(route.request().method()).toBe('DELETE');
			await addPart(2);
			await route.continue();
		},
		{ times: 1 }
	);
	await confirm.click();
	await expect(dialog.getByRole('alert')).toContainText('списания изменились');
	await expect(confirm).toBeDisabled();
	expect((await fetchOrder(request, order.id)).deleted_at).toBeNull();
	await dialog.getByRole('button', { name: 'Отмена' }).click();
	await remove.click();
	await expect(dialog).toContainText(`${item.name} (2 шт.)`);
	await confirm.click();
	await expect(page).toHaveURL(/\/orders(?:\?|$)/);
	expect((await fetchOrder(request, order.id)).deleted_at).not.toBeNull();
});

test('на телефоне удаление из меню панели закрывает её и обновляет список', async ({
	page,
	request
}) => {
	const model = uniq('Удаление');
	const order = await createOrder(request, { model });
	await page.setViewportSize({ width: 320, height: 640 });
	await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=all`);
	const row = page.getByRole('button', { name: new RegExp(`№ ${order.id}(?!\\d)`) });
	await row.click();
	const panel = page.getByRole('dialog', { name: `№ ${order.id}`, exact: true });
	await panel.getByRole('button', { name: 'Ещё действия' }).click();
	await page.getByRole('menuitem', { name: 'Удалить заказ' }).click();
	const dialog = confirmation(page, order.id);
	const confirm = dialog.getByRole('button', { name: 'Удалить заказ' });
	await expect(confirm).toBeEnabled();
	await expect(confirm).toBeInViewport({ ratio: 1 });
	expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	await confirm.click();
	await expect(panel).toBeHidden();
	await expect(row).toHaveCount(0);
	expect((await fetchOrder(request, order.id)).deleted_at).not.toBeNull();
});

test('удаление из списка показывает оплату и детали, отмена сохраняет выделение', async ({
	page,
	request
}) => {
	const model = uniq('Удаление');
	const clientName = uniq('Тестов Пётр');
	const { id } = await createOrder(request, { model, clientName, prepayment: 50_000 });
	const item = await writeOffConnector(request, id);
	const bar = await selectOrders(page, model, [id]);
	const remove = bar.getByRole('button', { name: 'Удалить', exact: true });
	await expect(remove).toBeInViewport({ ratio: 1 });
	await remove.click();
	const dialog = confirmation(page, id);
	await expect(dialog).toContainText(`Тест ${model} · ${clientName}`);
	await expect(dialog).toContainText('Предоплата 500 ₽');
	await expect(dialog).toContainText(`${item.name} (1 шт.)`);
	await dialog.getByRole('button', { name: 'Отмена' }).click();
	await expect(bar).toContainText('Выбрано 1');
	expect((await fetchOrder(request, id)).deleted_at).toBeNull();
	await remove.click();
	await dialog.getByRole('button', { name: 'Удалить заказ' }).click();
	await expect(bar).toBeHidden();
	await expect(page.getByRole('gridcell', { name: String(id), exact: true })).toHaveCount(0);
	expect((await fetchOrder(request, id)).deleted_at).not.toBeNull();
});

test('после группового удаления изменённый заказ остаётся выделенным', async ({
	page,
	request
}) => {
	const model = uniq('Группа');
	const first = await createOrder(request, { model });
	const second = await createOrder(request, { model });
	const bar = await selectOrders(page, model, [first.id, second.id]);
	await bar.getByRole('button', { name: 'Удалить', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Удалить 2 заказа?' });
	await expect(dialog).toContainText(`№ ${first.id}`);
	await expect(dialog).toContainText(`№ ${second.id}`);
	const confirm = dialog.getByRole('button', { name: 'Удалить 2 заказа' });
	await expect(confirm).toBeEnabled();
	await patchOrder(request, second.id, { malfunction: 'Не заряжается' });
	await confirm.click();
	const notices = page.getByRole('status', { name: 'Уведомления' });
	await expect(notices).toContainText(`№ ${second.id}`);
	await expect(notices).toContainText(/изменил/);
	await expect(bar).toContainText('Выбрано 1');
	const remaining = page.getByRole('checkbox', { name: 'Выбрать строку' });
	await expect(remaining).toHaveCount(1);
	await expect(remaining).toBeChecked();
	expect((await fetchOrder(request, first.id)).deleted_at).not.toBeNull();
	expect((await fetchOrder(request, second.id)).deleted_at).toBeNull();
});

test('право редактирования не открывает удаление в списке, карточке и панели', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Права') });
	await page.route('**/api/v1/auth/me', async (route) => {
		const response = await route.fetch();
		const me: CurrentUser = await response.json();
		await route.fulfill({
			response,
			json: { ...me, permissions: me.permissions.filter((p) => p !== 'orders_delete') }
		});
	});
	const bar = await selectOrders(page, order.model, [order.id]);
	await expect(bar.getByRole('button', { name: 'Удалить' })).toHaveCount(0);
	await bar.getByRole('button', { name: 'Снять выделение' }).click();
	await page.getByRole('gridcell', { name: String(order.id), exact: true }).click();
	const remove = page.getByRole('button', { name: 'Удалить', exact: true });
	await expect(page.getByRole('textbox', { name: 'Неисправность' })).toBeEditable();
	await expect(remove).toHaveCount(0);
	await page.getByRole('button', { name: 'Развернуть заказ' }).click();
	await expect(
		page.getByRole('dialog').getByRole('textbox', { name: 'Неисправность' })
	).toBeEditable();
	await expect(remove).toHaveCount(0);
});
