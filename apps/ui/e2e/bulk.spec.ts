import { expect, test, type Page } from '@playwright/test';
import {
	createOrder,
	fetchOrder,
	fetchPayments,
	masterId,
	patchOrder,
	statusId,
	uniq
} from './support/api';
import { mod } from './support/ui';

// Bulk actions of the selection bar on the server of 4173 (open mode: every permission). Each test
// makes its own orders with a unique model and selects them in the list narrowed to that model.

const gridOf = (page: Page) => page.getByRole('grid', { name: 'Заказы' });
const rowOf = (page: Page, id: number) =>
	gridOf(page)
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });
const barOf = (page: Page) => page.getByRole('region', { name: 'Выбранные строки' });
const toastsOf = (page: Page) => page.getByRole('status', { name: 'Уведомления' });

/** Opens the list narrowed to the marker (all statuses) and selects every row of it. */
async function selectAll(page: Page, marker: string, ids: number[]) {
	await page.goto(`/orders?q=${encodeURIComponent(marker)}&chips=all`);
	for (const id of ids) await expect(rowOf(page, id)).toBeVisible();
	await gridOf(page).getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
	await expect(barOf(page)).toContainText(`Выбрано ${ids.length}`);
}

/** An order ready to be issued: price, master and work done are filled in. */
async function readyOrder(request: Parameters<typeof createOrder>[0], model: string) {
	const o = await createOrder(request, {
		model,
		status_id: await statusId(request, 'Готов'),
		master: 'Тестов'
	});
	return patchOrder(request, o.id, { work_done: 'Чистка', final_price: 100000 });
}

test('bulk issue without date leaves the issue date empty', async ({ page, request }) => {
	const m = uniq('M');
	const issued = await statusId(request, 'Выдан');
	const a = await readyOrder(request, m);
	const b = await readyOrder(request, m);
	await selectAll(page, m, [a.id, b.id]);

	await barOf(page).getByRole('button', { name: 'Статус' }).click();
	await expect(page.getByRole('menuitem', { name: 'Выдан' })).toBeVisible();
	await expect(page.getByRole('menuitem', { name: 'Принят по гарантии' })).toHaveCount(0);
	await page.getByRole('menuitem', { name: 'Выдан' }).click();
	const dialog = page.getByRole('dialog', { name: 'Дата выдачи' });
	await expect(dialog).toBeVisible();
	await expect(dialog.getByRole('button', { name: 'Не ставить' })).toBeDisabled();
	for (const order of [a, b])
		await dialog
			.getByRole('group', { name: `Заказ № ${order.id}`, exact: true })
			.getByRole('checkbox', { name: /Оставить в долг/ })
			.check();
	await dialog.getByRole('button', { name: 'Не ставить' }).click();
	await expect(dialog).toBeHidden();

	await expect(toastsOf(page)).toContainText('Статус «Выдан» у 2 заказов');
	await expect(barOf(page)).toBeHidden();
	await expect(rowOf(page, a.id)).toContainText('Выдан');
	await expect(rowOf(page, b.id)).toContainText('Выдан');
	for (const o of [a, b]) {
		const after = await fetchOrder(request, o.id);
		expect(after.status_id).toBe(issued);
		expect(after.issued_at).toBeNull();
		expect(after.settlement?.kind).toBe('collectible');
	}
});

test('bulk issue now stamps the date and reports an order it could not issue', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const ready = await statusId(request, 'Готов');
	const issued = await statusId(request, 'Выдан');
	const good = await readyOrder(request, m);
	// No price, master and work done: the server does not issue it.
	const bad = await createOrder(request, { model: m, status_id: ready });
	await selectAll(page, m, [good.id, bad.id]);

	await barOf(page).getByRole('button', { name: 'Статус' }).click();
	await page.getByRole('menuitem', { name: 'Выдан' }).click();
	await page
		.getByRole('dialog', { name: 'Дата выдачи' })
		.getByRole('checkbox', { name: /Оставить в долг/ })
		.check();
	await page
		.getByRole('dialog', { name: 'Дата выдачи' })
		.getByRole('button', { name: 'Сейчас' })
		.click();

	await expect(toastsOf(page)).toContainText('Статус «Выдан» у 1 заказа');
	await expect(toastsOf(page)).toContainText(
		`Не удалось у 1 заказа: № ${bad.id} — заполните: базовая цена, мастер, выполненные работы`
	);
	const done = await fetchOrder(request, good.id);
	expect(done.status_id).toBe(issued);
	expect(done.issued_at).not.toBeNull();
	expect((await fetchOrder(request, bad.id)).status_id).toBe(ready);

	// Undo brings the issued one back and takes the date away again.
	await toastsOf(page).getByRole('button', { name: 'Отменить' }).click();
	await expect
		.poll(async () => {
			const back = await fetchOrder(request, good.id);
			return [back.status_id, back.issued_at];
		})
		.toEqual([ready, null]);
});

test('bulk master change and undo', async ({ page, request }) => {
	const m = uniq('M');
	const master = uniq('Мастер');
	await masterId(request, master);
	const a = await createOrder(request, { model: m, master: 'Антон' });
	const b = await createOrder(request, { model: m });
	await selectAll(page, m, [a.id, b.id]);

	await barOf(page).getByRole('button', { name: 'Мастер' }).click();
	await page.getByRole('menuitem', { name: master }).click();
	await expect(toastsOf(page)).toContainText(`Мастер «${master}» у 2 заказов`);
	await expect(rowOf(page, a.id)).toContainText(master);
	await expect(rowOf(page, b.id)).toContainText(master);
	expect((await fetchOrder(request, a.id)).master).toBe(master);
	expect((await fetchOrder(request, b.id)).master).toBe(master);

	await toastsOf(page).getByRole('button', { name: 'Отменить' }).click();
	await expect
		.poll(async () => [
			(await fetchOrder(request, a.id)).master,
			(await fetchOrder(request, b.id)).master
		])
		.toEqual(['Антон', '']);
	await expect(rowOf(page, a.id)).toContainText('Антон');

	// «Снять мастера» clears it.
	await gridOf(page).getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
	await barOf(page).getByRole('button', { name: 'Мастер' }).click();
	await page.getByRole('menuitem', { name: 'Снять мастера' }).click();
	await expect(toastsOf(page)).toContainText('Мастер снят у 2 заказов');
	expect((await fetchOrder(request, a.id)).master).toBe('');
});

test('bulk marks are set and cleared', async ({ page, request }) => {
	const m = uniq('M');
	const a = await createOrder(request, { model: m });
	const b = await createOrder(request, { model: m, need_call: true });
	await selectAll(page, m, [a.id, b.id]);

	await barOf(page).getByRole('button', { name: 'Отметки' }).click();
	await page.getByRole('menuitem', { name: 'Позвонить: поставить' }).click();
	await expect(toastsOf(page)).toContainText('Отметка «Позвонить» у 2 заказов');
	expect((await fetchOrder(request, a.id)).need_call).toBe(true);
	expect((await fetchOrder(request, b.id)).need_call).toBe(true);

	await gridOf(page).getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
	await barOf(page).getByRole('button', { name: 'Отметки' }).click();
	await page.getByRole('menuitem', { name: 'Заказать запчасть: поставить' }).click();
	await expect(toastsOf(page)).toContainText('Отметка «Заказать запчасть» у 2 заказов');
	expect((await fetchOrder(request, a.id)).need_parts).toBe(true);

	await gridOf(page).getByRole('checkbox', { name: 'Выбрать все видимые' }).click();
	await barOf(page).getByRole('button', { name: 'Отметки' }).click();
	await page.getByRole('menuitem', { name: 'Позвонить: снять' }).click();
	await expect(toastsOf(page)).toContainText('Отметка «Позвонить» снята у 2 заказов');
	expect((await fetchOrder(request, a.id)).need_call).toBe(false);
	expect((await fetchOrder(request, b.id)).need_call).toBe(false);
});

test('the bulk menus are unavailable while a batch is running', async ({ page, request }) => {
	const m = uniq('M');
	const master = uniq('Мастер');
	await masterId(request, master);
	const a = await createOrder(request, { model: m });
	const b = await createOrder(request, { model: m });
	await selectAll(page, m, [a.id, b.id]);

	// The writes wait until the test lets them go.
	let release: () => void = () => {};
	const gate = new Promise<void>((resolve) => (release = resolve));
	await page.route(/\/api\/v1\/orders\/\d+(\?.*)?$/, async (route) => {
		if (route.request().method() === 'PATCH') await gate;
		await route.fallback();
	});

	await barOf(page).getByRole('button', { name: 'Мастер' }).click();
	await page.getByRole('menuitem', { name: master }).click();
	// While busy the buttons show a spinner instead of the text: the four menu triggers (with «Печать») by their role.
	const menus = barOf(page).locator('button[aria-haspopup="menu"]');
	await expect(menus).toHaveCount(4);
	for (const menu of await menus.all()) await expect(menu).toBeDisabled();
	await expect(barOf(page).getByRole('button', { name: 'Удалить' })).toBeDisabled();
	release();
	await expect(toastsOf(page)).toContainText(`Мастер «${master}» у 2 заказов`);
	await expect(barOf(page)).toBeHidden();
});

test('when no order could be changed the selection stays and the toast says so', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const ready = await statusId(request, 'Готов');
	// No price, master and work done: the server issues neither of them.
	const a = await createOrder(request, { model: m, status_id: ready });
	const b = await createOrder(request, { model: m, status_id: ready });
	await selectAll(page, m, [a.id, b.id]);

	await barOf(page).getByRole('button', { name: 'Статус' }).click();
	await page.getByRole('menuitem', { name: 'Выдан' }).click();
	await page
		.getByRole('dialog', { name: 'Дата выдачи' })
		.getByRole('button', { name: 'Не ставить' })
		.click();

	await expect(toastsOf(page)).toContainText('Ничего не изменено: ');
	await expect(toastsOf(page)).toContainText(`№ ${a.id} — заполните:`);
	await expect(barOf(page)).toContainText('Выбрано 2');
	await expect(toastsOf(page).getByRole('button', { name: 'Отменить' })).toHaveCount(0);
});

test('bulk undo puts back the value of the moment of the action, not of the list', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const master = uniq('Мастер');
	await masterId(request, master);
	const a = await createOrder(request, { model: m, master: 'Антон' });
	await selectAll(page, m, [a.id]);
	// Someone else changes the master after the list was loaded.
	await patchOrder(request, a.id, { master_user_id: await masterId(request, 'Виктор') });

	await barOf(page).getByRole('button', { name: 'Мастер' }).click();
	await page.getByRole('menuitem', { name: master }).click();
	await expect(toastsOf(page)).toContainText(`Мастер «${master}» у 1 заказа`);
	await toastsOf(page).getByRole('button', { name: 'Отменить' }).click();
	await expect.poll(async () => (await fetchOrder(request, a.id)).master).toBe('Виктор');
});

test('массовая выдача принимает разные платежи по выбранным заказам', async ({ page, request }) => {
	const marker = uniq('Касса');
	const orders = [
		await readyOrder(request, marker),
		await readyOrder(request, marker),
		await readyOrder(request, marker)
	];
	const ids = orders.map((o) => o.id);
	await selectAll(page, marker, ids);
	await barOf(page).getByRole('button', { name: 'Статус' }).click();
	await page.getByRole('menuitem', { name: 'Выдан' }).click();
	const dialog = page.getByRole('dialog', { name: 'Дата выдачи' });
	await dialog
		.getByRole('textbox', { name: `Оплата по заказу № ${ids[0]}`, exact: true })
		.fill('1000');
	await dialog
		.getByRole('textbox', { name: `Оплата по заказу № ${ids[1]}`, exact: true })
		.fill('350,50');
	const partial = dialog.getByRole('group', { name: `Заказ № ${ids[1]}`, exact: true });
	await expect(dialog.getByRole('radio', { checked: true })).toHaveCount(0);
	await partial.getByRole('radio', { name: 'Перевод' }).check();
	await partial.getByLabel('Время оплаты').fill('00:00');
	await partial.getByRole('checkbox', { name: /Оставить в долг 649,50\s₽/ }).check();
	await dialog
		.getByRole('group', { name: `Заказ № ${ids[2]}`, exact: true })
		.getByRole('checkbox', { name: /Оставить в долг 1\s000\s₽/ })
		.check();
	await expect(dialog).toContainText(/Принимаем\s+1\s350,50\s₽/);
	await expect(dialog).toContainText(/Останется к оплате\s+1\s649,50\s₽/);
	const full = dialog.getByRole('group', { name: `Заказ № ${ids[0]}`, exact: true });
	await expect(full.getByText('Выберите способ оплаты')).toBeVisible();
	await expect(dialog.getByRole('button', { name: 'Сейчас' })).toBeDisabled();
	await expect(dialog.getByRole('button', { name: 'Не ставить' })).toBeDisabled();
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(dialog).toBeVisible();
	await full.getByRole('radio', { name: 'Карта' }).check();
	await dialog.getByRole('button', { name: 'Сейчас' }).click();
	await expect(toastsOf(page)).toContainText('Статус «Выдан» у 3 заказов');
	const results = await Promise.all(
		ids.map(async (id) => (await request.get(`/api/v1/orders/${id}/payments`)).json())
	);
	expect(results.map((r) => r.paid)).toEqual([100000, 35050, 0]);
	expect(results[0].payments[0].payment_method).toBe('card');
	expect(results[1].payments[0]).toMatchObject({
		payment_method: 'transfer',
		payment_time: '00:00:00',
		stage: 'at_issue'
	});
});

test('группа пропускает строку без решения и при повторе не дублирует уже принятый платёж', async ({
	page,
	request
}) => {
	const marker = uniq('Повтор');
	const first = await readyOrder(request, marker);
	const second = await readyOrder(request, marker);
	await selectAll(page, marker, [first.id, second.id]);
	const dialog = page.getByRole('dialog', { name: 'Дата выдачи' });
	const start = async () => {
		await barOf(page).getByRole('button', { name: 'Статус' }).click();
		await page.getByRole('menuitem', { name: 'Выдан' }).click();
		await expect(dialog).toBeVisible();
	};
	await start();
	await dialog
		.getByRole('textbox', { name: `Оплата по заказу № ${first.id}`, exact: true })
		.fill('1000');
	await dialog.getByRole('radio', { name: 'Наличные' }).check();
	await dialog
		.getByRole('textbox', { name: `Оплата по заказу № ${second.id}`, exact: true })
		.fill('100');
	await expect(dialog).toContainText(/Принимаем\s+1\s000\s₽/);
	await dialog.getByRole('button', { name: 'Сейчас' }).click();
	await expect(toastsOf(page)).toContainText(`№ ${second.id} — Нет решения об остатке`);
	await expect(barOf(page)).toContainText('Выбрано 1');
	expect((await fetchPayments(request, second.id)).paid).toBe(0);
	await start();
	await expect(dialog.getByRole('group', { name: `Заказ № ${first.id}`, exact: true })).toHaveCount(
		0
	);
	await dialog.getByRole('checkbox', { name: /Оставить в долг/ }).check();
	await dialog.getByRole('button', { name: 'Сейчас' }).click();
	await expect(barOf(page)).toBeHidden();
	expect((await fetchPayments(request, first.id)).payments).toHaveLength(1);
	expect((await fetchOrder(request, second.id)).settlement?.kind).toBe('collectible');
});

test('после частичной неудачи выделены только неизменённые заказы', async ({ page, request }) => {
	const marker = uniq('Пакет');
	const a = await createOrder(request, { model: marker });
	const b = await createOrder(request, { model: marker });
	await selectAll(page, marker, [a.id, b.id]);
	let rejected = false;
	await page.route(
		(url) => url.pathname === '/api/v1/orders/' + b.id,
		(route) => {
			if (!rejected && route.request().method() === 'PATCH') {
				rejected = true;
				return route.fulfill({
					status: 500,
					json: { code: 'internal', message: 'Не удалось сохранить заказ' }
				});
			}
			return route.continue();
		}
	);
	const mark = async () => {
		await barOf(page).getByRole('button', { name: 'Отметки' }).click();
		await page.getByRole('menuitem', { name: 'Позвонить: поставить' }).click();
	};
	await mark();
	await expect(barOf(page)).toContainText('Выбрано 1');
	await expect(rowOf(page, a.id)).toHaveAttribute('aria-selected', 'false');
	await expect(rowOf(page, b.id)).toHaveAttribute('aria-selected', 'true');
	expect((await fetchOrder(request, a.id)).need_call).toBe(true);
	expect((await fetchOrder(request, b.id)).need_call).toBe(false);
	await mark();
	await expect(barOf(page)).toBeHidden();
	expect((await fetchOrder(request, b.id)).need_call).toBe(true);
});

test('ошибка пакета после смены фильтра не возвращает выделение старого списка', async ({
	page,
	request
}) => {
	const marker = uniq('M');
	const next = uniq('F');
	const order = await createOrder(request, { model: marker });
	await selectAll(page, marker, [order.id]);
	const pending = Promise.withResolvers<void>();
	const started = Promise.withResolvers<void>();
	await page.route(
		(url) => url.pathname === '/api/v1/orders/' + order.id,
		async (route) => {
			if (route.request().method() !== 'PATCH') return route.continue();
			started.resolve();
			await pending.promise;
			return route.fulfill({
				status: 500,
				json: { code: 'internal', message: 'Не удалось сохранить заказ' }
			});
		}
	);
	try {
		await barOf(page).getByRole('button', { name: 'Отметки' }).click();
		await page.getByRole('menuitem', { name: 'Позвонить: поставить' }).click();
		await started.promise;
		await page.getByRole('searchbox', { name: 'Фильтр списка' }).fill(next);
		await expect(page).toHaveURL(new RegExp('q=' + next));
		await expect(barOf(page)).toBeHidden();
	} finally {
		pending.resolve();
	}
	await expect(toastsOf(page)).toContainText('Ничего не изменено');
	await expect(barOf(page)).toBeHidden();
});
