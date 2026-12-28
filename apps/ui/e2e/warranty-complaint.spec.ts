import { expect, type APIRequestContext, type Locator, type Page } from '@playwright/test';
import { test } from './support/intake';
import type { Order } from '$api/Order';
import {
	createOrder,
	fetchOrder,
	fetchPayments,
	issueOnCredit,
	patchOrder,
	statusId,
	uniq,
	warrantyIntake
} from './support/api';
import { orderPanel as panelOf } from './support/ui';

const complaintOf = (scope: Locator) =>
	scope.getByRole('region', { name: 'Жалоба по гарантии', exact: true });
const casesOf = (page: Page) =>
	page.getByRole('region', { name: 'Гарантийные случаи', exact: true });
const malfunctionOf = (scope: Locator) => scope.getByRole('textbox', { name: 'Неисправность' });
const allCases = (scope: Locator) =>
	complaintOf(scope).getByRole('link', { name: 'Все гарантийные случаи', exact: true });

async function holdHistory(page: Page, id: number) {
	const pending = Promise.withResolvers<void>();
	await page.route(`**/api/v1/orders/${id}/history?*`, async (route) => {
		await pending.promise;
		await route.continue();
	});
	return pending.resolve;
}

async function issuedOrder(request: APIRequestContext, model: string) {
	const order = await createOrder(request, {
		model,
		malfunction: uniq('Не включается'),
		master: uniq('Мастер'),
		status_id: await statusId(request, 'Готов')
	});
	const filled = await patchOrder(request, order.id, {
		work_done: 'Замена аккумулятора',
		final_price: 150000
	});
	return issueOnCredit(request, filled);
}

async function accept(page: Page, scope: Locator, id: number, text: string, day?: string) {
	await scope.getByRole('button', { name: 'Принять по гарантии…' }).click();
	const dialog = page.getByRole('dialog', { name: `Приём заказа № ${id} по гарантии` });
	await dialog.getByRole('textbox', { name: /^Жалоба/ }).fill(text);
	const date = dialog.getByRole('textbox', { name: /^Дата/ });
	if (day) await date.fill(day);
	const selected = await date.inputValue();
	expect(selected).toMatch(/^\d{2}\.\d{2}\.\d{4}$/);
	const response = page.waitForResponse((r) => r.url().includes(`/orders/${id}/warranty-case?`));
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	const res = await response;
	expect(res.ok(), await res.text()).toBe(true);
	const child = (await res.json()) as Order;
	expect(child.id).not.toBe(id);
	await expect(dialog).toBeHidden();
	return child;
}

async function expectComplaint(scope: Locator, problem: string, text: string, day: string) {
	const complaint = complaintOf(scope);
	await expect(complaint).toContainText(day);
	await expect(complaint).toContainText(text);
	await expect(malfunctionOf(scope)).toHaveValue(problem);
	const body = complaint.getByText(text, { exact: true });
	await expect(body).toBeVisible();
	expect(
		await body.evaluate(
			(el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight
		)
	).toBe(true);
	const box = await complaint.boundingBox();
	const field = await malfunctionOf(scope).boundingBox();
	expect(box!.y + box!.height).toBeLessThanOrEqual(field!.y);
}

async function decide(page: Page, scope: Locator, outcome: string, text: string) {
	const block = scope.getByRole('region', { name: 'Решение по гарантии' });
	await block.getByRole('button', { name: 'Указать решение' }).click();
	const dialog = page.getByRole('dialog', { name: 'Решение по гарантии' });
	await dialog.getByRole('combobox', { name: 'Результат проверки' }).click();
	await page.getByRole('option', { name: outcome, exact: true }).click();
	await dialog.getByRole('textbox', { name: /Заключение мастера/ }).fill(text);
	await dialog.getByRole('button', { name: /Сохранить решение/ }).click();
	await expect(dialog).toBeHidden();
	await expect(block).toContainText(outcome);
	await expect(block).toContainText(text);
}

for (const price of [0, 500]) {
	test(`после залития выдача без ремонта за ${price} ₽ сохраняет первый платёж`, async ({
		page,
		request
	}) => {
		const source = await createOrder(request, {
			model: uniq('Дисплей'),
			master: 'Тестов',
			prepayment: 500000,
			warranty: '30 дней'
		});
		const filled = await patchOrder(request, source.id, {
			work_done: 'Замена дисплея',
			final_price: 500000
		});
		const issued = await request.post(
			`/api/v1/orders/${source.id}/issue?version=${filled.version}`,
			{ data: { expected_paid: 500000 } }
		);
		await expect(issued).toBeOK();
		const original = await fetchOrder(request, source.id);
		const first = await fetchPayments(request, source.id);
		await page.goto(`/orders/${source.id}`);
		const card = page.getByRole('main');
		const text = uniq('Пропало изображение');
		const child = await accept(page, card, source.id, text);
		await expect(page).toHaveURL(new RegExp(`/orders/${child.id}$`));
		await expect(malfunctionOf(card)).toHaveValue(text);
		await expect(card).toContainText(`По заказу № ${source.id}`);
		await expect(casesOf(page)).toContainText('По этому ремонту повторных обращений пока нет');
		await expect(card.getByRole('button', { name: /^Выдать/ })).toBeDisabled();
		await expect(card.getByRole('button', { name: 'Внести предоплату…' })).toHaveCount(0);
		await card
			.getByRole('radiogroup', { name: 'Статус' })
			.getByRole('radio', { name: 'Диагностика' })
			.check();
		await expect
			.poll(async () => (await fetchOrder(request, child.id)).status_id)
			.toBe(await statusId(request, 'Диагностика'));
		await decide(page, card, 'Негарантийный случай', 'Следы жидкости под дисплеем');
		await card.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${child.id}` });
		await issue.getByRole('combobox', { name: 'Результат' }).click();
		await page.getByRole('option', { name: 'Отказ клиента' }).click();
		await issue.getByRole('textbox', { name: /Причина отказа/ }).fill('Отказался от замены');
		if (price) {
			await issue.getByRole('combobox', { name: /^Мастер/ }).click();
			await page.getByRole('option', { name: 'Тестов', exact: true }).click();
			await issue.getByRole('textbox', { name: 'Стоимость диагностики' }).fill(String(price));
			await expect(issue.getByRole('textbox', { name: 'Платит сейчас' })).toHaveValue(
				String(price)
			);
			await issue.getByRole('radio', { name: 'Наличные' }).check();
		}
		await expect(issue).not.toContainText('К возврату');
		await issue.getByRole('button', { name: 'Выдать без печати' }).click();
		await expect(issue).toBeHidden();
		expect((await fetchPayments(request, child.id)).paid).toBe(price * 100);
		expect(await fetchPayments(request, source.id)).toEqual(first);
		const after = await fetchOrder(request, source.id);
		expect(after).toEqual({
			...original,
			device: { ...original.device, device_version: after.device!.device_version }
		});
		await page.goto(`/orders/${source.id}#warranty-cases`);
		await expect(casesOf(page)).toContainText(text);
		await expect(casesOf(page)).toContainText('Негарантийный случай');
		await casesOf(page)
			.getByRole('link', { name: `№ ${child.id}` })
			.click();
		await expect(page).toHaveURL(new RegExp(`/orders/${child.id}$`));
		await expect(card).toContainText('Следы жидкости под дисплеем');
	});
}

async function showOldCases(page: Page, id: number, text: string) {
	await page.route(`**/api/v1/orders/${id}/warranty-cases`, (route) =>
		route.fulfill({
			json: [
				{
					id: 99,
					order_id: null,
					warranty_state: null,
					complaint: text,
					at: '2026-10-15T00:00:00',
					active: true
				},
				{
					id: 98,
					order_id: null,
					warranty_state: null,
					complaint: 'Не заряжается',
					at: '2026-10-15T00:00:00',
					active: false
				}
			]
		})
	);
}

test('старая жалоба до обновления остаётся в своей карточке, ссылка ждёт журнал', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('До обновления') });
	const text = uniq('Снова гаснет');
	await showOldCases(page, order.id, text);
	await page.goto(`/orders?q=${encodeURIComponent(order.model)}&chips=all`);
	const unlock = await holdHistory(page, order.id);
	await page.getByRole('gridcell', { name: String(order.id), exact: true }).click();
	const panel = panelOf(page, order.id);
	await expectComplaint(panel, order.malfunction, text, '15.10.2026');
	await expect(complaintOf(panel)).toContainText('общий расчёт');
	const address = page.url();
	try {
		await allCases(panel).click();
		await expect(page).toHaveURL(address);
		await expect(casesOf(page).getByRole('listitem')).toHaveCount(2);
	} finally {
		unlock();
	}
	await expect(casesOf(page)).toBeInViewport();
});

for (const failed of [false, true]) {
	test(`ссылка на гарантии прокручивает карточку, даже если журнал ${failed ? 'недоступен' : 'пуст'}`, async ({
		page,
		request
	}) => {
		const order = await createOrder(request, { model: uniq('Гарантия') });
		await page.route(`**/api/v1/orders/${order.id}/history?*`, (route) =>
			failed ? route.abort() : route.fulfill({ json: { items: [], total: 0 } })
		);
		await page.goto(`/orders/${order.id}#warranty-cases`);
		await expect(page.getByRole('region', { name: 'История изменений' })).toContainText(
			failed ? 'Историю не удалось загрузить' : 'Пока нет записей'
		);
		await expect(casesOf(page)).toContainText('Гарантийных случаев не было');
		await expect(casesOf(page)).toBeInViewport({ ratio: 0.99 });
	});
}

test.describe('На телефоне', () => {
	test.use({ viewport: { width: 360, height: 720 }, hasTouch: true });

	test('поздний ответ журнала не возвращает на вкладку истории', async ({ page, request }) => {
		const order = await createOrder(request, { model: uniq('Вкладка') });
		const releaseHistory = await holdHistory(page, order.id);
		const tab = page.getByRole('tab', { name: 'Заказ', exact: true });
		try {
			await page.goto(`/orders/${order.id}#warranty-cases`);
			await expect(casesOf(page)).toContainText('Гарантийных случаев не было');
			await tab.tap();
			await expect(tab).toHaveAttribute('aria-selected', 'true');
		} finally {
			releaseHistory();
		}
		await expect(
			page.getByText(`Заказ № ${order.id} принят`, { exact: true }).first()
		).toBeAttached();
		await expect(tab).toHaveAttribute('aria-selected', 'true');
	});

	test('при масштабе 150% видны номер, навигация и действия, в другом заказе жалобы нет', async ({
		page,
		request
	}) => {
		const model = uniq('Панель');
		const source = await issuedOrder(request, model);
		const complaint = uniq('Нет подсветки');
		const current = await warrantyIntake(request, source.id, complaint);
		const other = await createOrder(request, { model, malfunction: uniq('Зависает') });
		await page.addInitScript(() =>
			localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
		);
		await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=all&sort=id&desc=0`);
		await page.getByRole('button', { name: new RegExp(`№ ${current.id}(?!\\d)`) }).tap();
		const panel = panelOf(page, current.id);
		await expect(malfunctionOf(panel)).toHaveValue(complaint);
		await expect(panel.getByRole('region', { name: 'Решение по гарантии' })).toContainText(
			`По заказу № ${source.id}`
		);
		const heading = panel.getByRole('heading', { name: `№ ${current.id}`, exact: true });
		await expect(heading).toBeVisible();
		expect(await heading.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
		for (const name of ['Назад', 'Следующая запись', 'Предыдущая запись', 'Ещё действия']) {
			await expect(panel.getByRole('button', { name, exact: true })).toBeInViewport({
				ratio: 0.99
			});
		}
		await panel.getByRole('button', { name: 'Следующая запись' }).tap();
		const neighbor = panelOf(page, other.id);
		await expect(malfunctionOf(neighbor)).toHaveValue(other.malfunction);
		await expect(complaintOf(neighbor)).toHaveCount(0);
		await expect(neighbor).not.toContainText(complaint);
	});

	test('длинная жалоба читается в панели и карточке, из карточки открывается история', async ({
		page,
		request
	}) => {
		const order = await issuedOrder(request, uniq('Смартфон'));
		const text = `Проверить при зарядке.\n${'Отходит кабель. '.repeat(24)}${'А'.repeat(100)}\nКонец жалобы`;
		await page.goto(`/orders?q=${encodeURIComponent(order.model)}&chips=all`);
		await page.getByRole('button', { name: new RegExp(`№ ${order.id}(?!\\d)`) }).tap();
		const panel = panelOf(page, order.id);
		const child = await accept(page, panel, order.id, text);
		const card = page.getByRole('main');
		for (const scope of [panelOf(page, child.id), card]) {
			if (scope === card) await page.goto(`/orders/${child.id}`);
			await expect(malfunctionOf(scope)).toHaveValue(text);
			const box = await malfunctionOf(scope).boundingBox();
			expect(box!.x).toBeGreaterThanOrEqual(0);
			expect(box!.x + box!.width).toBeLessThanOrEqual(360);
		}
		await page.goto(`/orders/${order.id}#warranty-cases`);
		await expect(page).toHaveURL(/#warranty-cases$/);
		await expect(card.getByRole('tab', { name: 'История' })).toHaveAttribute(
			'aria-selected',
			'true'
		);
		await expect(casesOf(page)).toContainText(text);
		await expect(casesOf(page)).toBeInViewport();
	});
});

for (const [state, label, price] of [
	['covered', 'Гарантия подтверждена', 0],
	['extras', 'Гарантия с платными дополнительными работами', 700],
	['rejected', 'Негарантийный случай', 4000],
	['no_fault', 'Неисправность не обнаружена', 0]
] as const) {
	test(`Расчёт нового заказа · ${label} · ${price} ₽`, async ({ page, request }) => {
		const sale = await createOrder(request, {
			model: uniq('Замена'),
			master: 'Тестов',
			warranty: '30 дней',
			prepayment: 500000
		});
		const filled = await patchOrder(request, sale.id, {
			work_done: 'Замена дисплея',
			final_price: 500000
		});
		await expect(
			await request.post(`/api/v1/orders/${sale.id}/issue?version=${filled.version}`, {
				data: { expected_paid: 500000 }
			})
		).toBeOK();
		const original = await fetchPayments(request, sale.id);
		const child = await warrantyIntake(request, sale.id, 'Снова нет изображения');
		await page.goto(`/orders/${child.id}`);
		const card = page.getByRole('main');
		const conclusion =
			state === 'no_fault' ? 'Во время проверки изображение не пропадало' : uniq('Результат');
		await decide(page, card, label, conclusion);
		await card.getByRole('button', { name: /^Выдать/ }).click();
		const issue = page.getByRole('dialog', { name: `Выдача заказа № ${child.id}` });
		await expect(issue).toContainText(conclusion);
		if (state === 'no_fault') {
			await expect(issue.getByRole('combobox', { name: 'Результат' })).toContainText(
				'Только диагностика'
			);
			await expect(issue.getByRole('textbox', { name: /Заключение диагностики/ })).toHaveValue(
				conclusion
			);
			await issue.getByRole('textbox', { name: 'Стоимость диагностики' }).fill('0');
		} else {
			await issue
				.getByRole('textbox', { name: /^Выполненные работы/ })
				.fill(
					state === 'extras'
						? 'Замена дисплея по гарантии. Наклейка защитного стекла'
						: 'Установлен новый дисплей'
				);
			const amount = issue.getByRole('textbox', { name: /^Базовая цена/ });
			if (state === 'covered') {
				await expect(amount).toBeDisabled();
				await expect(amount).toHaveValue('0');
			} else await amount.fill(String(price));
			if (state !== 'rejected')
				await expect(issue.getByRole('combobox', { name: 'Гарантия' })).toHaveValue('');
		}
		await issue.getByRole('combobox', { name: /^Мастер/ }).click();
		await page.getByRole('option', { name: 'Тестов', exact: true }).click();
		const payment = issue.getByRole('textbox', { name: 'Платит сейчас' });
		if (price) {
			await expect
				.poll(async () => (await payment.inputValue()).replace(/\s/g, ''))
				.toBe(String(price));
			await issue.getByRole('radio', { name: 'Наличные' }).check();
		} else await expect(payment).toHaveCount(0);
		await issue.getByRole('button', { name: 'Выдать без печати' }).click();
		await expect(issue).toBeHidden();
		const result = await fetchOrder(request, child.id);
		expect(result.device?.warranty_state).toBe(state);
		expect(result.issued_at).not.toBeNull();
		expect(result.final_price).toBe(price * 100);
		expect((await fetchPayments(request, child.id)).paid).toBe(price * 100);
		expect(await fetchPayments(request, sale.id)).toEqual(original);
	});
}

for (const broken of ['обрыв JSON', 'нет связи']) {
	test(`Быстрый гарантийный приём · ${broken} после сохранения заказа`, async ({
		page,
		request
	}) => {
		const first = await issuedOrder(request, uniq('Потерянный ответ'));
		await page.goto(`/orders/${first.id}`);
		const card = page.getByRole('main');
		await card.getByRole('button', { name: 'Принять по гарантии…' }).click();
		const dialog = page.getByRole('dialog', { name: `Приём заказа № ${first.id} по гарантии` });
		const details = dialog.getByRole('textbox', { name: /^Жалоба/ });
		await details.fill('Нет изображения');
		let saved = 0;
		const bodies: unknown[] = [];
		const errors: string[] = [];
		page.on('pageerror', (e) => errors.push(e.message));
		await page.route(`**/api/v1/orders/${first.id}/warranty-case?**`, async (route) => {
			bodies.push(route.request().postDataJSON());
			if (saved) return route.continue();
			const response = await route.fetch();
			expect(response.ok()).toBe(true);
			saved = ((await response.json()) as Order).id;
			if (broken === 'обрыв JSON') await route.fulfill({ response, body: '{"id":' });
			else await route.abort('failed');
		});
		const submit = dialog.getByRole('button', { name: /^Принять/ });
		await submit.click();
		await expect(dialog).toContainText('повторите приём');
		await expect(details).toBeDisabled();
		await expect(details).toHaveValue('Нет изображения');
		await expect(dialog.getByRole('textbox', { name: /^Дата/ })).toBeDisabled();
		await submit.click();
		await expect(dialog).toBeHidden();
		await expect(page).toHaveURL(new RegExp(`/orders/${saved}$`));
		expect(errors).toEqual([]);
		expect(bodies).toHaveLength(2);
		expect(bodies[0]).toEqual(bodies[1]);
		expect(
			await (await request.get(`/api/v1/orders/${first.id}/warranty-cases`)).json()
		).toHaveLength(1);
	});
}

test('Приёмщик сверяет изменения исходного заказа без потери жалобы и даты', async ({
	page,
	request
}) => {
	const first = await issuedOrder(request, uniq('Сверка основания'));
	await page.goto(`/orders/${first.id}`);
	await page.getByRole('main').getByRole('button', { name: 'Принять по гарантии…' }).click();
	const form = page.getByRole('dialog', { name: `Приём заказа № ${first.id} по гарантии` });
	await expect(form).toContainText(first.model);
	const text = form.getByRole('textbox', { name: /^Жалоба/ });
	await text.fill('Выключается сам');
	const date = form.getByRole('textbox', { name: /^Дата/ });
	const day = await date.inputValue();
	const action = form.getByRole('button', { name: /^Принять/ });
	const changed = await patchOrder(request, first.id, {
		work_done: 'Замена дисплея и аккумулятора'
	});
	const result = () =>
		page.waitForResponse((r) => r.url().includes(`/orders/${first.id}/warranty-case?`));
	const conflict = result();
	await action.click();
	expect((await conflict).status()).toBe(409);
	await expect(form).toContainText(changed.work_done);
	await expect(action).toBeDisabled();
	await form.getByRole('button', { name: 'Подтвердить изменения' }).click();
	await expect(text).toHaveValue('Выключается сам');
	await expect(date).toHaveValue(day);
	const accepted = result();
	await action.click();
	const response = await accepted;
	expect(response.ok(), await response.text()).toBe(true);
	const second = (await response.json()) as Order;
	expect(second.malfunction).toBe('Выключается сам');
	expect(second.device?.related_order_id).toBe(first.id);
	await expect(page).toHaveURL(new RegExp(`/orders/${second.id}$`));
});

test('переход к гарантиям в развёрнутой панели не добавляет лишний шаг назад', async ({
	page,
	request
}) => {
	const model = uniq('Back');
	const order = await createOrder(request, { model });
	await showOldCases(page, order.id, uniq('Снова гаснет'));
	await page.goto(`/orders?q=${model}&chips=all`);
	await page.getByRole('gridcell', { name: String(order.id), exact: true }).click();
	await panelOf(page, order.id).getByRole('button', { name: 'Развернуть заказ' }).click();
	const card = panelOf(page, order.id);
	await allCases(card).click();
	await expect(casesOf(page)).toBeInViewport();
	await card.getByRole('button', { name: 'Закрыть', exact: true }).first().click();
	await expect(page).toHaveURL(new RegExp(`/orders\\?q=${model}`));
});

test('ссылка на связанный заказ меняет заказ в развёрнутой панели и сохраняет правки', async ({
	page,
	request
}) => {
	const model = uniq('Переход');
	const source = await issuedOrder(request, model);
	const text = uniq('Шум');
	const child = await warrantyIntake(request, source.id, text);
	await page.goto('/orders?q=' + encodeURIComponent(model) + '&chips=all');
	await page.getByRole('gridcell', { name: String(source.id), exact: true }).click();
	const panel = panelOf(page, source.id);
	await panel.getByRole('button', { name: 'Развернуть заказ' }).click();
	const link = casesOf(page).getByRole('link', { name: '№ ' + child.id, exact: true });
	await expect(link).toHaveAttribute('href', '/orders/' + child.id);
	await malfunctionOf(panel).fill('Изменено до перехода');
	await link.click();
	const next = panelOf(page, child.id);
	await expect(malfunctionOf(next)).toHaveValue(text);
	await expect(next.getByRole('button', { name: 'Свернуть заказ' })).toBeVisible();
	expect((await fetchOrder(request, source.id)).malfunction).toBe('Изменено до перехода');
});
