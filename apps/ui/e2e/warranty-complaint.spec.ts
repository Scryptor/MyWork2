import { expect, test, type APIRequestContext, type Locator, type Page } from '@playwright/test';
import { createOrder, fetchOrder, issueOnCredit, patchOrder, statusId, uniq } from './support/api';

const panelOf = (page: Page, id: number) =>
	page.getByRole('dialog', { name: new RegExp(`^№ ${id}(?!\\d)`) });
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
	await dialog.getByRole('button', { name: /^Принять/ }).click();
	await expect(dialog).toBeHidden();
	return selected;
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

test('последняя жалоба остаётся до выдачи, оба обращения за один день видны в истории', async ({
	page,
	request
}) => {
	const marker = uniq('Заказ');
	const order = await issuedOrder(request, marker);
	const other = await createOrder(request, { model: marker, malfunction: uniq('Разбит экран') });
	const first = uniq('Быстро разряжается. ' + 'Мерцает экран. '.repeat(24));
	const second = uniq('Не видит зарядку');
	await page.goto(`/orders?q=${encodeURIComponent(marker)}&chips=all&sort=id&desc=0`);
	const cell = page.getByRole('gridcell', { name: String(order.id), exact: true });
	await cell.click();
	const panel = panelOf(page, order.id);
	await expect(malfunctionOf(panel)).toHaveValue(order.malfunction);
	await expect(complaintOf(panel)).toHaveCount(0);
	const day = await accept(page, panel, order.id, first);
	await expectComplaint(panel, order.malfunction, first, day);
	await panel
		.getByRole('radiogroup', { name: 'Статус' })
		.getByRole('radio', { name: 'Диагностика' })
		.check();
	await expect
		.poll(async () => (await fetchOrder(request, order.id)).status_id)
		.toBe(await statusId(request, 'Диагностика'));
	await expectComplaint(panel, order.malfunction, first, day);

	await panel.getByRole('button', { name: 'Следующая запись' }).click();
	const neighbor = panelOf(page, other.id);
	await expect(malfunctionOf(neighbor)).toHaveValue(other.malfunction);
	await expect(complaintOf(neighbor)).toHaveCount(0);
	await expect(neighbor).not.toContainText(first);
	await neighbor.getByRole('button', { name: 'Предыдущая запись' }).click();
	await expectComplaint(panel, order.malfunction, first, day);
	// Длинная жалоба увеличит высоту списка статусов над гарантийными случаями.
	const releaseHistory = await holdHistory(page, order.id);
	const history = casesOf(page);
	try {
		await allCases(panel).click();
		await expect(page).toHaveURL(new RegExp(`/orders/${order.id}#warranty-cases$`));
		await expect(history).toContainText(first);
	} finally {
		releaseHistory();
	}
	await expect(page.getByRole('region', { name: 'Статусы и сроки' })).toContainText('Диагностика');
	await expect(history).toBeInViewport();

	await page.goto(`/orders/${order.id}`);
	const card = page.getByRole('main');
	await expectComplaint(card, order.malfunction, first, day);
	await card.getByRole('button', { name: /^Выдать/ }).click();
	const issue = page.getByRole('dialog', { name: `Выдача заказа № ${order.id}` });
	await issue.getByRole('button', { name: 'Выдать без печати' }).click();
	await expect(issue).toBeHidden();
	await expect(complaintOf(card)).toHaveCount(0);
	await expect(history).toContainText(first);
	expect((await fetchOrder(request, order.id)).status_id).toBe(await statusId(request, 'Выдан'));
	await accept(page, card, order.id, second, day);
	await expectComplaint(card, order.malfunction, second, day);
	await expect(complaintOf(card)).not.toContainText(first);
	await allCases(card).click();
	await expect(page).toHaveURL(/#warranty-cases$/);
	await expect(history).toBeInViewport();
	await expect(history.getByRole('listitem')).toHaveCount(2);
	await expect(history).toContainText(first);
	await expect(history).toContainText(second);
	await page.reload();
	await expectComplaint(card, order.malfunction, second, day);
	await expect(complaintOf(card)).not.toContainText(first);
	expect((await fetchOrder(request, order.id)).malfunction).toBe(order.malfunction);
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
		const current = await issuedOrder(request, model);
		const other = await createOrder(request, { model, malfunction: uniq('Зависает') });
		const complaint = uniq('Нет подсветки');
		const response = await request.post(
			`/api/v1/orders/${current.id}/warranty-case?version=${current.version}`,
			{
				data: { complaint }
			}
		);
		await expect(response).toBeOK();
		await page.addInitScript(() =>
			localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
		);
		await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=all&sort=id&desc=0`);
		await page.getByRole('button', { name: new RegExp(`№ ${current.id}(?!\\d)`) }).tap();
		const panel = panelOf(page, current.id);
		await expect(complaintOf(panel)).toContainText(complaint);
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
		const day = await accept(page, panel, order.id, text);
		const card = page.getByRole('main');
		for (const scope of [panel, card]) {
			if (scope === card) await page.goto(`/orders/${order.id}`);
			await expectComplaint(scope, order.malfunction, text, day);
			const box = await complaintOf(scope).boundingBox();
			expect(box!.x).toBeGreaterThanOrEqual(0);
			expect(box!.x + box!.width).toBeLessThanOrEqual(360);
		}
		await allCases(card).tap();
		await expect(page).toHaveURL(/#warranty-cases$/);
		await expect(card.getByRole('tab', { name: 'История' })).toHaveAttribute(
			'aria-selected',
			'true'
		);
		await expect(casesOf(page)).toContainText(text);
		await expect(casesOf(page)).toBeInViewport();
	});
});
