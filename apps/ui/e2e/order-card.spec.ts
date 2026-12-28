import { readFile } from 'node:fs/promises';
import { expect, type Page } from '@playwright/test';
import { test } from './support/intake';
import { parseDate } from '@internationalized/date';
import type { ServicePoint } from '$api/ServicePoint';
import {
	createOrder,
	deleteOrder,
	fetchOrder,
	fetchPayments,
	issueOnCredit,
	patchOrder,
	setStatus,
	statusId,
	uniq
} from './support/api';
import { mod, openOrderLink, orderPanel as panelOf } from './support/ui';

// The full order card on the server of 4173 (open mode: every permission). Each test makes its own
// orders with a unique model.

const gridOf = (page: Page) => page.getByRole('grid', { name: 'Заказы' });
const rowOf = (page: Page, id: number) =>
	gridOf(page)
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });
const cardOf = (page: Page) => page.getByRole('main');
const regionOf = (page: Page, name: string) => cardOf(page).getByRole('region', { name });
const toastsOf = (page: Page) => page.getByRole('status', { name: 'Уведомления' });

/** Opens the card at its address and waits for the order's fields. */
async function openCard(page: Page, id: number) {
	await page.goto(`/orders/${id}`);
	await expect(cardOf(page).getByRole('heading', { name: `№ ${id}`, level: 1 })).toBeVisible();
	await expect(cardOf(page).getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
}

for (const width of [1366, 390]) {
	test(`при прокрутке карточки номер и действия остаются на месте, поля видны под ними при ширине ${width}`, async ({
		page,
		request
	}) => {
		await page.setViewportSize({ width, height: 720 });
		const order = await createOrder(request, { model: uniq('Прокрутка') });
		await openCard(page, order.id);
		const card = cardOf(page);
		const toolbar = [
			card.getByRole('heading', { level: 1, name: `№ ${order.id}` }),
			card.getByRole('button', { name: 'Назад', exact: true }),
			card.getByRole('button', { name: 'Открыть папку заказа', exact: true }),
			card.getByRole('button', { name: /^Выдать/ }),
			card.getByRole('button', { name: 'Печать', exact: true }),
			width === 390
				? card.getByRole('button', { name: /^Статус:/ })
				: card.getByRole('radio', { name: 'Диагностика' })
		];
		const draft = card.getByRole('textbox', { name: 'Новая запись' });
		const fault = card.getByRole('textbox', { name: 'Неисправность' });
		await expect(draft).toBeVisible();
		await page.evaluate(() => document.fonts.ready);
		await expect(draft).not.toBeInViewport();
		for (const item of toolbar) await expect(item).toBeInViewport({ ratio: 0.99 });
		const initial = await Promise.all(toolbar.map(async (item) => (await item.boundingBox())!));
		const bottom = Math.max(...initial.map((box) => box.y + box.height));

		await draft.click();
		await expect(draft).toBeFocused();
		await expect(draft).toBeInViewport({ ratio: 0.99 });
		await expect(fault).not.toBeInViewport();
		expect((await draft.boundingBox())!.y).toBeGreaterThanOrEqual(bottom);
		for (const [i, item] of toolbar.entries()) {
			await expect(item).toBeInViewport({ ratio: 0.99 });
			expect(Math.abs((await item.boundingBox())!.y - initial[i]!.y)).toBeLessThan(1);
		}

		// Возврат к полю с клавиатуры не должен увести его под закреплённые кнопки.
		await fault.focus();
		await expect(fault).toBeFocused();
		await expect(fault).toBeInViewport({ ratio: 0.99 });
		expect((await fault.boundingBox())!.y).toBeGreaterThanOrEqual(bottom);
		if (width === 390) {
			const files = card.getByRole('tab', { name: 'Файлы' });
			const tabY = (await files.boundingBox())!.y;
			await fault.fill('Нет изображения');
			await expect(card.getByText('✓ Сохранено')).toBeInViewport();
			expect(Math.abs((await files.boundingBox())!.y - tabY)).toBeLessThan(1);

			await draft.focus();
			await expect(files).toBeInViewport();
			await files.click();
			await expect(regionOf(page, 'Фото')).toBeInViewport();
			await card.getByRole('tab', { name: 'Заказ' }).click();
			await expect(regionOf(page, 'Клиент')).toBeInViewport();
		}
	});
}

test.describe('Низкий экран', () => {
	test.use({ hasTouch: true, viewport: { width: 640, height: 360 } });

	test('в горизонтальном режиме при 150 % кнопки не обрезаются', async ({ page, request }) => {
		await page.addInitScript(() =>
			localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
		);
		const order = await createOrder(request, {
			model: uniq('Поворот'),
			status_id: await statusId(request, 'Согласование с клиентом')
		});
		await openCard(page, order.id);
		const card = cardOf(page);
		// Телефон и строка загрузки платежей меняют высоту карточки над полем комментария.
		await expect(regionOf(page, 'Клиент').getByRole('link', { name: /^\+7/ })).toBeVisible();
		await expect(card.getByRole('button', { name: /Внести предоплату/ })).toBeEnabled();
		await page.evaluate(() => document.fonts.ready);
		for (const name of [/^Выдать/, /^Печать$/, /^Статус:/, /^Открыть папку заказа$/]) {
			await expect(card.getByRole('button', { name })).toBeInViewport({ ratio: 0.99 });
		}
		const draft = card.getByRole('textbox', { name: 'Новая запись' });
		await draft.focus();
		await expect(draft).toBeFocused();
		await expect(draft).toBeInViewport({ ratio: 0.99 });
		await expect(card.getByRole('button', { name: /^Выдать/ })).toBeInViewport({ ratio: 0.99 });
	});
});

test('карточка разделена на блоки, три списка над работами и один заголовок фото', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	const created = await request.post('/api/v1/service-points', { data: { name: uniq('Точка') } });
	await expect(created).toBeOK();
	const point: ServicePoint = await created.json();
	const rack = await request.post('/api/v1/stock/racks', {
		data: {
			code: 'R' + uniq().slice(-6).toUpperCase(),
			label: uniq('Стеллаж'),
			shelves: 2,
			cells_per_shelf: 2,
			service_point_id: point.id
		}
	});
	await expect(rack).toBeOK();
	const order = await createOrder(request, { model: uniq('Блоки'), service_point_id: point.id });
	await openCard(page, order.id);
	const card = cardOf(page);
	for (const name of ['Клиент', 'Ремонт', 'Деньги', 'Устройство', 'Для сервиса']) {
		await expect(card.getByRole('region', { name, exact: true })).toBeVisible();
	}
	const side = card.getByRole('complementary');
	await expect(side.getByText('Фото', { exact: true }).filter({ visible: true })).toHaveCount(1);
	await expect(side.getByRole('button', { name: 'Добавить фото' })).toHaveText('Добавить фото');
	const repair = regionOf(page, 'Ремонт');
	const lists = ['Мастер', 'Точка', 'Место устройства'].map((name) =>
		repair.getByRole('combobox', { name, exact: true })
	);
	for (const field of lists) await expect(field).toBeVisible();
	await page.evaluate(() => document.fonts.ready);
	const fault = (await repair.getByRole('textbox', { name: 'Неисправность' }).boundingBox())!;
	const work = (await repair.getByRole('textbox', { name: 'Выполненные работы' }).boundingBox())!;
	const boxes = await Promise.all(lists.map(async (field) => (await field.boundingBox())!));
	for (const [i, box] of boxes.entries()) {
		expect(box.y).toBeGreaterThan(fault.y + fault.height);
		expect(Math.abs(box.y - boxes[0]!.y)).toBeLessThan(1);
		if (i > 0) expect(box.x).toBeGreaterThan(boxes[i - 1]!.x + boxes[i - 1]!.width);
		expect(box.y + box.height).toBeLessThan(work.y);
	}
	expect(Math.abs(work.x - fault.x)).toBeLessThan(1);
	expect(Math.abs(work.width - fault.width)).toBeLessThan(1);
});

test('длинный список статусов в карточке можно развернуть и свернуть', async ({
	page,
	request
}) => {
	const order = await createOrder(request, {
		model: uniq('Этапы'),
		status_id: await statusId(request, 'Диагностика')
	});
	for (const name of ['Согласовано', 'Принят в работу', 'Ждёт запчасть']) {
		await setStatus(request, order.id, await statusId(request, name));
	}
	await openCard(page, order.id);
	const statuses = regionOf(page, 'Статусы и сроки');
	await expect(statuses.getByRole('listitem')).toHaveCount(3);
	await expect(statuses).toContainText('Ждёт запчасть');
	await statuses.getByRole('button', { name: 'Все статусы (4)', expanded: false }).click();
	await expect(statuses.getByRole('listitem')).toHaveCount(4);
	await expect(statuses).toContainText(`Заказ № ${order.id} принят`);
	await statuses.getByRole('button', { name: 'Свернуть статусы', expanded: true }).click();
	await expect(statuses.getByRole('listitem')).toHaveCount(3);
});

test('разворот панели сохраняет историю статусов и положение в списке', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, {
		model: m,
		status_id: await statusId(request, 'Диагностика')
	});
	await setStatus(request, o.id, await statusId(request, 'Готов'));

	await page.goto(`/orders?q=${encodeURIComponent(m)}&chips=all`);
	await rowOf(page, o.id).getByRole('gridcell').nth(3).click();
	const panel = panelOf(page, o.id);
	await expect(panel.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	await panel.getByRole('button', { name: 'Развернуть заказ' }).click();

	await expect(panel.getByRole('button', { name: 'Свернуть заказ' })).toBeVisible();
	const card = panel;
	await expect(card.getByRole('heading', { name: new RegExp('№ ' + o.id) })).toContainText(
		'Тест ' + m
	);
	const timeline = panel.getByRole('region', { name: 'Статусы и сроки' });
	await expect(timeline).toContainText('Статус: «Диагностика» → «Готов»');
	await expect(timeline).toContainText(`Заказ № ${o.id} принят`);
	await expect(
		card.getByRole('radiogroup', { name: 'Статус' }).getByRole('radio', { name: 'Готов' })
	).toBeChecked();
	await expect(card.getByRole('button', { name: /^Выдать/ })).toBeVisible();

	// Not issued: nothing to return to work or to take under warranty, so no ⋯.
	await expect(card.getByRole('button', { name: 'Ещё действия' })).toHaveCount(0);

	// A status picked in the card goes to the timeline.
	await card.getByRole('radio', { name: 'Ждёт запчасть' }).check();
	await expect(toastsOf(page)).toContainText(`№ ${o.id} → Ждёт запчасть`);
	await expect(timeline).toContainText('Статус: «Готов» → «Ждёт запчасть»');

	await card.getByRole('button', { name: 'Свернуть заказ' }).click();
	await panel.getByRole('button', { name: 'Закрыть', exact: true }).first().click();
	await expect(page).toHaveURL(new RegExp(`/orders\\?q=${m}`));
	await expect(rowOf(page, o.id)).toContainText('Ждёт запчасть');
});

test('without a previous page «←» leads to the orders list', async ({ page, request }) => {
	const o = await createOrder(request, { model: uniq('M') });
	await openCard(page, o.id);
	await cardOf(page).getByRole('button', { name: 'Назад' }).click();
	await expect(page).toHaveURL(/\/orders$/);
});

test('«Назад» в браузере сохраняет комплектность без Enter и без смены фокуса', async ({
	page,
	request
}) => {
	const model = uniq('M');
	const o = await createOrder(request, { model });
	const list = `/orders?q=${encodeURIComponent(model)}&chips=all`;
	await page.goto(list);
	await openOrderLink(page, o.id);
	const input = cardOf(page).getByRole('combobox', { name: 'Комплектность' });
	await input.fill('Шнур питания');
	await expect(input).toBeFocused();
	await page.evaluate(() => history.back());
	await expect(page).toHaveURL(new RegExp(`/orders\\?q=${model}`));
	await expect
		.poll(async () => (await fetchOrder(request, o.id)).completeness)
		.toBe('Шнур питания');
});

test('warranty case on an issued order', async ({ page, request }) => {
	const m = uniq('M');
	const o = await createOrder(request, {
		model: m,
		status_id: await statusId(request, 'Готов'),
		master: 'Тестов'
	});
	const filled = await patchOrder(request, o.id, { work_done: 'Чистка', final_price: 100000 });
	await issueOnCredit(request, filled);
	const issuedAt = (await fetchOrder(request, o.id)).issued_at;
	expect(issuedAt).not.toBeNull();

	// Из выданных заказов сразу открывается то же обращение, что и в панели.
	await page.goto(`/orders?q=${encodeURIComponent(m)}&chips=issued`);
	await rowOf(page, o.id).getByRole('button', { name: 'Принять по гарантии…' }).click();
	const first = page.getByRole('dialog', { name: `Приём заказа № ${o.id} по гарантии` });
	await expect(first).toBeVisible();
	const complaint = first.getByRole('textbox', { name: /^Жалоба/ });
	await complaint.fill('Проверить ещё раз');
	await complaint.press('Escape');
	await expect(first).toBeHidden();
	const panel = panelOf(page, o.id);
	await expect(panel.getByRole('button', { name: 'Принять по гарантии…' })).toBeVisible();
	await panel.getByRole('button', { name: 'Закрыть', exact: true }).click();
	await expect(panel).toBeHidden();

	await openCard(page, o.id);
	const card = cardOf(page);
	await card.getByRole('button', { name: 'Ещё действия' }).click();
	await page.getByRole('menuitem', { name: 'Принять по гарантии…' }).click();
	const dialog = page.getByRole('dialog', { name: `Приём заказа № ${o.id} по гарантии` });
	await expect(dialog).toBeVisible();
	// The complaint is required.
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	await expect(dialog.getByRole('textbox', { name: /^Жалоба/ })).toHaveAttribute(
		'aria-invalid',
		'true'
	);
	const made = page.waitForResponse((r) => r.url().includes(`/orders/${o.id}/warranty-case?`));
	await dialog.getByRole('textbox', { name: /^Жалоба/ }).fill('Снова не заряжается');
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(dialog).toBeHidden();

	await expect(
		card
			.getByRole('radiogroup', { name: 'Статус' })
			.getByRole('radio', { name: 'Принят по гарантии' })
	).toBeChecked();
	const child = (await (await made).json()) as { id: number };
	expect(child.id).not.toBe(o.id);
	await expect(page).toHaveURL(new RegExp(`/orders/${child.id}$`));
	await expect(card.getByRole('textbox', { name: 'Неисправность' })).toHaveValue(
		'Снова не заряжается'
	);
	const after = await fetchOrder(request, o.id);
	expect(after.status_id).toBe(await statusId(request, 'Выдан'));
	expect(after.issued_at).toBe(issuedAt);
	await openCard(page, o.id);
	await expect(regionOf(page, 'Гарантийные случаи')).toContainText('Снова не заряжается');
});

test('the card edits the device and opens from Ctrl F with Ctrl/⌘+Enter', async ({
	page,
	request
}) => {
	const m = uniq('M');
	const o = await createOrder(request, {
		model: m,
		serial: '356789104512345',
		completeness: 'Зарядка',
		device_condition: 'Царапины на корпусе'
	});
	await page.goto('/orders');
	await expect(gridOf(page)).toBeVisible();
	await page.keyboard.press(`${await mod(page)}+KeyF`);
	const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
	await palette.getByRole('combobox').fill(String(o.id));
	await expect(palette.getByRole('option').first()).toContainText(`№ ${o.id}`);
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(page).toHaveURL(new RegExp(`/orders/${o.id}$`));

	const card = cardOf(page);
	const model = card.getByRole('textbox', { name: 'Модель' });
	await expect(model).toHaveValue(m);
	await model.fill(`${m}-Pro`);
	await card.getByRole('textbox', { name: 'IMEI/серийный' }).fill('356789104512346');
	await card.getByRole('combobox', { name: 'Цвет' }).fill('Синий');
	const completeness = card.getByRole('combobox', { name: 'Комплектность' });
	await expect(card.getByRole('button', { name: 'Убрать: Зарядка' })).toBeVisible();
	await completeness.click();
	await completeness.fill('Чехол');
	await page.getByRole('option', { name: 'Чехол', exact: true }).click();
	await card.getByRole('button', { name: 'Убрать: Царапины на корпусе' }).click();
	const condition = card.getByRole('combobox', { name: 'Внешнее состояние' });
	await condition.click();
	await condition.fill('Царапины');
	await page.getByRole('option', { name: 'Царапины', exact: true }).click();
	await condition.fill('скол угла');
	await card.getByRole('textbox', { name: 'Неисправность' }).click();
	await expect(card.getByText('✓ Сохранено')).toBeVisible();
	await expect
		.poll(async () => {
			const after = await fetchOrder(request, o.id);
			return [after.model, after.serial, after.color, after.completeness, after.device_condition];
		})
		.toEqual([`${m}-Pro`, '356789104512346', 'Синий', 'Зарядка, Чехол', 'Царапины, скол угла']);
	// The header shows the new model.
	await expect(card.getByText(`Тест ${m}-Pro`)).toBeVisible();

	// В одной колонке остаётся также краткая сводка об устройстве.
	await page.goto(`/orders?q=${encodeURIComponent(m)}&chips=all`);
	await rowOf(page, o.id).getByRole('gridcell').nth(3).click();
	const panel = panelOf(page, o.id);
	await expect(panel.getByRole('textbox', { name: 'Неисправность' })).toBeVisible();
	await expect(panel.getByText(`Смартфон · Тест · ${m}-Pro · Синий`)).toBeVisible();
	const details = panel.getByRole('button', { name: 'Сведения об устройстве' });
	await expect(details).toHaveAttribute('aria-expanded', 'false');
	await expect(panel.getByText('Комплектность: Зарядка, Чехол')).toBeHidden();
	await details.click();
	await expect(details).toHaveAttribute('aria-expanded', 'true');
	await expect(panel.getByText('Комплектность: Зарядка, Чехол')).toBeVisible();
	await expect(panel.getByText('Внешнее состояние: Царапины, скол угла')).toBeVisible();
	await expect(panel.getByRole('textbox', { name: 'Модель' })).toHaveValue(m + '-Pro');
	await expect(panel.getByRole('combobox', { name: 'Комплектность' })).toBeEditable();
});

test('the card sets the pattern key with «Готово»; closing without it changes nothing', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M'), device_pattern: '1596' });
	await openCard(page, o.id);
	const field = cardOf(page).getByRole('button', { name: 'Графический ключ', exact: true });
	await expect(field).toHaveText('Задан, 4 точки');
	const popover = page.getByRole('dialog', { name: 'Графический ключ', exact: true });
	const point = (n: number) => popover.getByRole('button', { name: `Точка ${n}`, exact: true });

	// Esc drops what was pressed.
	await field.click();
	await expect(popover).toContainText('1 · 5 · 9 · 6');
	await popover.getByRole('button', { name: 'Сбросить' }).click();
	await point(3).click();
	await page.keyboard.press('Escape');
	await expect(popover).toBeHidden();
	await expect(field).toHaveText('Задан, 4 точки');

	await field.click();
	await popover.getByRole('button', { name: 'Сбросить' }).click();
	// A single drag, including a fast diagonal over the middle point.
	await point(7).scrollIntoViewIfNeeded();
	const move = async (n: number) => {
		const box = await point(n).boundingBox();
		if (!box) throw new Error('Точка скрыта');
		await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps: 6 });
	};
	await move(7);
	await page.mouse.down();
	await move(3);
	await move(9);
	await page.mouse.up();
	await expect(popover).toContainText('7 · 5 · 3 · 6 · 9');
	await popover.getByRole('button', { name: 'Готово' }).click();
	await expect(popover).toBeHidden();
	await expect(field).toHaveText('Задан, 5 точек');
	await expect.poll(async () => (await fetchOrder(request, o.id)).device_pattern).toBe('75369');
	// The history says what changed, not the pattern.
	const history = regionOf(page, 'История изменений');
	await expect(history).toContainText('Изменено: графический ключ');
	await expect(history).not.toContainText('75369');
});

/** PATCH requests of one order. */
const patchesOf = (id: number) => (url: URL) => url.pathname === `/api/v1/orders/${id}`;

test('leaving the card right after typing saves the text first', async ({ page, request }) => {
	const o = await createOrder(request, { model: uniq('M') });
	await openCard(page, o.id);
	// A slow server: leaving must wait for the answer.
	await page.route(patchesOf(o.id), async (route) => {
		if (route.request().method() === 'PATCH') await new Promise((r) => setTimeout(r, 700));
		await route.continue();
	});
	const card = cardOf(page);
	await card.getByRole('textbox', { name: 'Выполненные работы' }).fill('Чистка платы');
	await card.getByRole('button', { name: 'Назад' }).click();
	await expect(page).toHaveURL(/\/orders$/);
	expect((await fetchOrder(request, o.id)).work_done).toBe('Чистка платы');
});

test('a save that fails keeps the user on the card', async ({ page, request }) => {
	const o = await createOrder(request, { model: uniq('M') });
	await openCard(page, o.id);
	const patches = patchesOf(o.id);
	await page.route(patches, (route) =>
		route.request().method() === 'PATCH' ? route.abort('internetdisconnected') : route.continue()
	);
	const card = cardOf(page);
	const work = card.getByRole('textbox', { name: 'Выполненные работы' });
	await work.fill('Замена кнопки');
	await card.getByRole('button', { name: 'Назад' }).click();
	await expect(toastsOf(page)).toContainText(`Изменения № ${o.id} не сохранены`);
	await expect(page).toHaveURL(new RegExp(`/orders/${o.id}$`));
	await expect(card.getByText('Не сохранено')).toBeVisible();
	await expect(card.getByRole('button', { name: 'Повторить' })).toBeVisible();

	// A link of the sidebar waits for the save as well.
	await page
		.getByRole('navigation', { name: 'Разделы' })
		.getByRole('link', { name: /^Заказы/ })
		.click();
	await expect(toastsOf(page).getByText(`Изменения № ${o.id} не сохранены`)).toHaveCount(2);
	await expect(card.getByText('Не сохранено')).toBeVisible();
	await expect(page).toHaveURL(new RegExp(`/orders/${o.id}$`));
	await expect(work).toHaveValue('Замена кнопки');

	await page.unroute(patches);
	await card.getByRole('button', { name: 'Повторить' }).click();
	await expect(card.getByText('✓ Сохранено')).toBeVisible();
	await card.getByRole('button', { name: 'Назад' }).click();
	await expect(page).toHaveURL(/\/orders$/);
	expect((await fetchOrder(request, o.id)).work_done).toBe('Замена кнопки');
});

test('an order deleted elsewhere: own edits can be dropped and the card left', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('M') });
	await openCard(page, o.id);
	await deleteOrder(request, o.id);
	const card = cardOf(page);
	const work = card.getByRole('textbox', { name: 'Выполненные работы' });
	await work.fill('Замена кнопки');
	await expect(card.getByText('Не сохранено: заказ удалён')).toBeVisible();
	await card.getByRole('button', { name: 'Назад' }).click();
	await expect(toastsOf(page)).toContainText(`Изменения № ${o.id} не сохранены: заказ удалён`);
	await expect(page).toHaveURL(new RegExp(`/orders/${o.id}$`));

	await card.getByRole('button', { name: 'Отбросить мои правки' }).click();
	await expect(work).toHaveValue('');
	await card.getByRole('button', { name: 'Назад' }).click();
	await expect(page).toHaveURL(/\/orders$/);
});

test('the order of the card does not open in the panel over it', async ({ page, request }) => {
	const [shown, other] = [
		await createOrder(request, { model: uniq('M') }),
		await createOrder(request, { model: uniq('M') })
	];
	await openCard(page, shown.id);
	async function find(id: number) {
		await page.keyboard.press(`${await mod(page)}+KeyF`);
		const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
		await palette.getByRole('combobox').fill(String(id));
		await expect(palette.getByRole('option').first()).toContainText(`№ ${id}`);
		await page.keyboard.press('Enter');
		await expect(palette).toBeHidden();
	}
	await find(other.id);
	await expect(panelOf(page, other.id)).toBeVisible();
	// The card's own order: the panel makes way for the card instead of a second editor.
	await find(shown.id);
	await expect(panelOf(page, other.id)).toBeHidden();
	await expect(panelOf(page, shown.id)).toHaveCount(0);
	await expect(
		cardOf(page).getByRole('heading', { name: `№ ${shown.id}`, level: 1 })
	).toBeVisible();
});

test('closing the tab with unsaved text asks first', async ({ page, request }) => {
	const o = await createOrder(request, { model: uniq('M') });
	await openCard(page, o.id);
	await page.route(patchesOf(o.id), (route) =>
		route.request().method() === 'PATCH' ? route.abort('internetdisconnected') : route.continue()
	);
	const card = cardOf(page);
	await card.getByRole('textbox', { name: 'Выполненные работы' }).fill('Замена кнопки');
	await expect(card.getByText('Не сохранено')).toBeVisible();
	const asked = page.waitForEvent('dialog');
	await page.close({ runBeforeUnload: true });
	const dialog = await asked;
	expect(dialog.type()).toBe('beforeunload');
	await dialog.dismiss();
	expect(page.isClosed()).toBe(false);
});

test('короткая история занимает высоту записей и не добавляет остановку для Tab', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { model: uniq('История') });
	await openCard(page, o.id);
	const history = regionOf(page, 'История изменений');
	const entries = history.getByRole('group', { name: 'История изменений' });
	await expect(entries.getByRole('listitem')).toHaveCount(1);
	await expect(entries).not.toHaveAttribute('tabindex', '0');
	expect(await entries.evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(0);
	expect((await entries.boundingBox())!.height).toBeLessThanOrEqual(
		(await entries.getByRole('list').boundingBox())!.height + 1
	);
});

test('длинная история прокручивается под заголовком и догружается по 50 записей', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	const o = await createOrder(request, { model: uniq('M') });
	for (let i = 1; i <= 55; i++)
		await patchOrder(request, o.id, { internal_comment: `Запись ${i}` });
	await openCard(page, o.id);
	const history = regionOf(page, 'История изменений');
	const heading = history.getByRole('heading', { name: 'История изменений' });
	const entries = history.getByRole('group', { name: 'История изменений' });
	const more = entries.getByRole('button', { name: 'Показать ещё' });
	await expect(entries.getByRole('listitem')).toHaveCount(50);
	await expect(entries).toHaveAttribute('tabindex', '0');
	await history.scrollIntoViewIfNeeded();
	await entries.focus();
	await expect(heading).toBeInViewport();
	await expect(more).not.toBeInViewport();
	const top = (await heading.boundingBox())!.y;
	const height = (await history.boundingBox())!.height;
	await entries.press('End');
	await expect(more).toBeInViewport({ ratio: 0.99 });
	expect(Math.abs((await heading.boundingBox())!.y - top)).toBeLessThan(1);
	await more.click();
	await expect(entries.getByRole('listitem')).toHaveCount(56);
	await expect(more).toHaveCount(0);
	expect(Math.abs((await history.boundingBox())!.height - height)).toBeLessThan(1);
	await expect(entries.getByRole('listitem').first()).not.toBeInViewport();
	await entries.press('End');
	await expect(entries.getByRole('listitem').last()).toBeInViewport({ ratio: 0.99 });
	await expect(heading).toBeInViewport();
});

test('crossing 1024px does not rebuild the card: the focus stays in the field', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1200, height: 800 });
	const o = await createOrder(request, { model: uniq('M') });
	await openCard(page, o.id);
	const field = cardOf(page).getByRole('textbox', { name: 'Неисправность' });
	await field.fill('Не включается');
	await expect(field).toBeFocused();
	const handle = await field.elementHandle();
	await page.setViewportSize({ width: 900, height: 800 });
	await expect(cardOf(page).getByRole('tablist')).toBeVisible();
	await expect(field).toBeFocused();
	expect(await handle!.evaluate((el) => el.isConnected)).toBe(true);
	await expect(field).toHaveValue('Не включается');
	await page.setViewportSize({ width: 1200, height: 800 });
	await expect(cardOf(page).getByRole('tablist')).toHaveCount(0);
	await expect(field).toBeFocused();
	expect(await handle!.evaluate((el) => el.isConnected)).toBe(true);
});

test.describe('narrower than 1024px', () => {
	test.use({ viewport: { width: 900, height: 800 } });

	test('narrow card uses tabs', async ({ page, request }) => {
		const o = await createOrder(request, { model: uniq('M') });
		await openCard(page, o.id);
		const tabs = cardOf(page).getByRole('tablist');
		await expect(tabs.getByRole('tab', { name: 'Заказ' })).toHaveAttribute('aria-selected', 'true');
		await expect(regionOf(page, 'Статусы и сроки')).toBeHidden();
		await tabs.getByRole('tab', { name: 'История' }).click();
		await expect(regionOf(page, 'Статусы и сроки')).toContainText(`Заказ № ${o.id} принят`);
		await expect(cardOf(page).getByRole('textbox', { name: 'Неисправность' })).toBeHidden();
	});

	test('the tabs have panels named by their tab', async ({ page, request }) => {
		const o = await createOrder(request, { model: uniq('M') });
		await openCard(page, o.id);
		const card = cardOf(page);
		const names = ['Заказ', 'История', 'Файлы'];
		for (const active of names) {
			await card.getByRole('tab', { name: active }).click();
			await expect(card.getByRole('tabpanel', { name: active })).toBeVisible();
			for (const other of names.filter((n) => n !== active)) {
				await expect(card.getByRole('tabpanel', { name: other })).toHaveCount(0);
			}
			// Every tab points at an existing panel.
			for (const name of names) {
				const controls = await card.getByRole('tab', { name }).getAttribute('aria-controls');
				expect(controls).toBeTruthy();
				expect(await page.locator(`[id="${controls}"]`).count()).toBe(1);
			}
		}
	});
});

test('срок с выдачи виден в панели и карточке и меняется вместе с датой', async ({
	page,
	request
}) => {
	const model = uniq('Срок');
	const order = await createOrder(request, {
		model,
		master: uniq('Мастер'),
		status_id: await statusId(request, 'Готов')
	});
	const today = parseDate(order.received_at.slice(0, 10));
	const filled = await patchOrder(request, order.id, { work_done: 'Чистка', final_price: 100000 });
	await issueOnCredit(request, filled);
	await patchOrder(request, order.id, {
		received_at: today.subtract({ days: 8 }).toString() + 'T09:00:00',
		issued_at: today.subtract({ days: 6 }).toString() + 'T18:00:00'
	});

	await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=issued`);
	await rowOf(page, order.id).getByRole('gridcell').nth(3).click();
	const panel = panelOf(page, order.id);
	const info = panel.getByRole('button', { name: /Даты и сотрудники/ });
	const card = page.getByRole('dialog', { name: 'Даты и сотрудники', exact: true });
	await info.click();
	await expect(card.getByText('6 дней назад', { exact: true })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(card).toBeHidden();
	await expect.soft(info).toBeFocused();
	await panel.getByRole('button', { name: 'Развернуть заказ' }).click();
	await info.click();
	await expect(card.getByText('6 дней назад', { exact: true })).toBeVisible();
	await card.getByRole('button', { name: 'Изменить даты' }).click();
	const dates = page.getByRole('dialog', { name: 'Даты заказа' });
	const edited = today.subtract({ days: 2 }).toString().split('-').reverse().join('.');
	await dates.getByRole('textbox', { name: 'Дата выдачи' }).fill(edited);
	await dates.getByRole('button', { name: 'Сохранить' }).click();
	await expect(dates).toBeHidden();
	await expect.soft(info).toBeFocused();
	await info.click();
	await expect(card.getByText(`выдан ${edited}`, { exact: true })).toBeVisible();
	await expect(card.getByText('2 дня назад', { exact: true })).toBeVisible();
});

test('на телефоне при 150 % видны прошлая выдача и действия заказа', async ({ page, request }) => {
	await page.setViewportSize({ width: 320, height: 820 });
	await page.addInitScript(() =>
		localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
	);
	const order = await createOrder(request, { model: uniq('Возврат') });
	const today = parseDate(order.received_at.slice(0, 10));
	await patchOrder(request, order.id, {
		received_at: today.subtract({ days: 1005 }).toString() + 'T09:00:00',
		issued_at: today.subtract({ days: 1001 }).toString() + 'T18:00:00'
	});

	await openCard(page, order.id);
	const card = cardOf(page);
	await expect(card.getByText(/^выдавался /)).toBeInViewport({ ratio: 0.99 });
	await expect(card.getByText(/1\s?001 день назад/)).toBeInViewport({ ratio: 0.99 });
	const folder = card.getByRole('button', { name: 'Открыть папку заказа', exact: true });
	await expect(folder).toBeInViewport({ ratio: 0.99 });
	const issue = card.getByRole('button', { name: /^Выдать/ });
	await expect(issue).toBeInViewport({ ratio: 0.99 });
	await expect(card.getByRole('button', { name: 'Печать', exact: true })).toBeInViewport({
		ratio: 0.99
	});
	// Папка в строке номера оставляет место для длинного сочетания клавиш на Linux и Windows.
	const box = (await folder.boundingBox())!;
	expect(box.y + box.height).toBeLessThanOrEqual((await issue.boundingBox())!.y);
});

test('правка дат в карточке сохраняет день приёма и выдачи', async ({ page, request }) => {
	const o = await createOrder(request, { model: uniq('Даты') });
	await patchOrder(request, o.id, {
		issued_at: '2026-03-05T16:07:08',
		received_at: '2026-03-01T10:11:12'
	});
	await openCard(page, o.id);
	await page.getByRole('button', { name: 'Изменить даты' }).click();
	const d = page.getByRole('dialog', { name: 'Даты заказа' });
	await d.getByRole('textbox', { name: 'Дата приёма' }).fill('02.03.2026');
	await d.getByRole('textbox', { name: 'Дата выдачи' }).fill('06.03.2026');
	// Переход на вкладки сохраняет открытый диалог и введённые даты.
	await page.setViewportSize({ width: 820, height: 780 });
	await expect(page.getByRole('tablist', { includeHidden: true })).toBeVisible();
	await expect(d).toBeVisible();
	await d.getByRole('button', { name: 'Сохранить' }).click();
	await expect(d).toBeHidden();
	const fresh = await fetchOrder(request, o.id);
	expect(fresh.received_at).toBe('2026-03-02T10:11:12');
	expect(fresh.issued_at).toBe('2026-03-06T16:07:08');
});

test('выбор точки выдачи и ячейки в карточке', async ({ page, request }) => {
	const shop = uniq('Пункт');
	const response = await request.post('/api/v1/service-points', { data: { name: shop } });
	expect(response.ok()).toBe(true);
	const point = await response.json();
	const code = 'R' + uniq().slice(-6).toUpperCase();
	const rack = await request.post('/api/v1/stock/racks', {
		data: { code, label: shop, shelves: 2, cells_per_shelf: 2, service_point_id: point.id }
	});
	expect(rack.ok(), await rack.text()).toBe(true);
	const { id } = await rack.json();
	const o = await createOrder(request, {
		model: uniq('Хранение'),
		status_id: await statusId(request, 'Диагностика')
	});
	await openCard(page, o.id);
	await page.getByRole('combobox', { name: 'Место устройства' }).click();
	await page.getByRole('option', { name: new RegExp(code + '-1-2') }).click();
	await expect
		.poll(async () => (await fetchOrder(request, o.id)).storage_cell)
		.toEqual({ rack_id: id, shelf: 1, cell: 2 });
	await page.getByRole('radio', { name: 'Готов', exact: true }).check();
	await page.getByRole('combobox', { name: 'Точка выдачи' }).click();
	await page.getByRole('option', { name: shop, exact: true }).click();
	await expect.poll(async () => (await fetchOrder(request, o.id)).pickup_point_id).toBe(point.id);
	expect((await fetchOrder(request, o.id)).service_point_id).toBeNull();
});

test('выкуп сохраняется без акта и платежа, отдельная отмена возвращает заказ в работу', async ({
	page,
	request
}) => {
	const order = await createOrder(request, {
		model: uniq('Выкуп'),
		status_id: await statusId(request, 'Готов')
	});
	await openCard(page, order.id);
	const card = cardOf(page);
	await card.getByRole('button', { name: /^Выдать/ }).click();
	const issue = page.getByRole('dialog', { name: `Выдача заказа № ${order.id}` });
	await issue.getByRole('combobox', { name: 'Результат' }).click();
	await page.getByRole('option', { name: 'Выкуп сервисом' }).click();
	await expect(issue.getByRole('button', { name: /^Выдать/ })).toHaveCount(0);
	await issue.getByRole('textbox', { name: /Сумма выкупа/ }).fill('4000');
	await issue.getByRole('textbox', { name: /Пояснение к выкупу/ }).fill('Согласовано на запчасти');
	await issue.getByRole('button', { name: 'Оформить выкуп' }).click();
	await expect(issue).toBeHidden();
	await expect(page.getByRole('dialog', { name: /^Акт выдачи/ })).toHaveCount(0);
	expect((await fetchPayments(request, order.id)).paid).toBe(0);
	expect((await fetchOrder(request, order.id)).settlement).toMatchObject({
		kind: 'buyout',
		buyout: 400_000
	});
	await page.reload();
	const money = regionOf(page, 'Деньги');
	await expect(money).toContainText(/Согласовано к выплате.*4\s000\s₽/);
	await expect(card.getByRole('button', { name: /Принять по гарантии/ })).toHaveCount(0);
	await card.getByRole('button', { name: 'Печать', exact: true }).click();
	await expect(page.getByRole('menuitem', { name: 'Наклейка' })).toBeVisible();
	await expect(page.getByRole('menuitem', { name: /Акт выдачи/ })).toHaveCount(0);
	await page.keyboard.press('Escape');
	await money.getByRole('button', { name: /Отменить выкуп/ }).click();
	const cancel = page.getByRole('dialog', { name: /Отмена выкупа/ });
	await cancel.getByRole('textbox', { name: /Основание/ }).fill('Договорённость отменена');
	await cancel.getByRole('button', { name: /Подтвердить/ }).click();
	await expect(cancel).toBeHidden();
	await expect(card.getByRole('button', { name: /^Выдать/ })).toBeVisible();
	expect((await fetchOrder(request, order.id)).status_id).toBe(order.status_id);
	expect((await fetchPayments(request, order.id)).paid).toBe(0);
});

test('уступка при частичной оплате показывает выручку и не создаёт лишний платёж', async ({
	page,
	request
}) => {
	const order = await createOrder(request, {
		model: uniq('Уступка'),
		master: 'Тестов',
		prepayment: 50_000,
		status_id: await statusId(request, 'Готов')
	});
	await patchOrder(request, order.id, { work_done: 'Чистка', final_price: 350_000 });
	await openCard(page, order.id);
	await cardOf(page)
		.getByRole('button', { name: /^Выдать/ })
		.click();
	const issue = page.getByRole('dialog', { name: `Выдача заказа № ${order.id}` });
	const amount = issue.getByRole('textbox', { name: 'Платит сейчас' });
	await expect(amount).toHaveValue(/^3\s000$/);
	await amount.fill('1000');
	await issue.getByRole('radio', { name: 'Наличные' }).check();
	await expect(issue.getByRole('button', { name: 'Выдать без печати' })).toBeEnabled();
	await issue.getByRole('button', { name: 'Уступить остаток…' }).click();
	await expect(issue.getByRole('button', { name: 'Выдать без печати' })).toBeDisabled();
	await expect(issue).toContainText(/Уступка 2\s000\s₽.*выручка 1\s500\s₽/);
	await issue.getByRole('combobox', { name: /Основание/ }).click();
	await page.getByRole('option', { name: 'Гарантия', exact: true }).click();
	await issue.getByRole('button', { name: 'Выдать без печати' }).click();
	await expect(issue).toBeHidden();
	expect(await fetchOrder(request, order.id)).toMatchObject({
		final_price: 350_000,
		settlement: { kind: 'waived', waiver: 200_000, reason: 'Гарантия' }
	});
	const payments = await fetchPayments(request, order.id);
	expect(payments.paid).toBe(150_000);
	expect(payments.payments).toHaveLength(2);
});

test('журнал сохраняет отказ записи удалённого заказа после загрузки страницы заново', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Журнал') });
	await openCard(page, order.id);
	await deleteOrder(request, order.id);
	const card = cardOf(page);
	await card.getByRole('textbox', { name: 'Выполненные работы' }).fill('Замена кнопки');
	await expect(card.getByText('Не сохранено: заказ удалён')).toBeVisible();
	await card.getByRole('button', { name: 'Отбросить мои правки' }).click();
	await page.goto('/settings/about');
	await page.getByRole('button', { name: 'Журнал для поддержки' }).click();
	const save = page.getByRole('button', { name: 'Сохранить журнал (.txt)' });
	await expect(save).toBeEnabled();
	const text = await page.getByLabel('Содержимое файла').inputValue();
	expect(text).toContain('Последняя проблема');
	expect(text).toContain('Все разделы · Вся история');
	expect(text).toMatch(/личные данные.*Не пересылайте/);
	expect(text).toContain('/orders/' + order.id);
	expect(text).toMatch(/HTTP 4\d\d/);
	expect(text).toContain('Сервер ·');
	expect(text).toContain('Без входа');
	expect(text).toContain('Запись удалена');
	const downloading = page.waitForEvent('download');
	await save.click();
	expect(await readFile(await (await downloading).path(), 'utf8')).toBe(text);
});

test('историю и статусы можно повторно загрузить после обрыва', async ({ page, request }) => {
	const order = await createOrder(request, { model: uniq('Проверка истории') });
	await page.route(`**/api/v1/orders/${order.id}/history?*`, (route) => route.abort(), {
		times: 1
	});
	await openCard(page, order.id);
	const card = cardOf(page);
	await expect(card.getByRole('button', { name: 'Повторить загрузку статусов' })).toBeVisible();
	await card.getByRole('button', { name: 'Повторить загрузку истории' }).click();
	for (const name of ['Статусы и сроки', 'История изменений']) {
		const region = regionOf(page, name);
		await expect(region).toContainText(`Заказ № ${order.id} принят`);
		await expect(region).not.toContainText('Историю не удалось загрузить');
	}
});
