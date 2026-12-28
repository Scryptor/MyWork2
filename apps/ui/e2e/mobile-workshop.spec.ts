import { expect, type Page } from '@playwright/test';
import { test } from './support/intake';
import type { Order } from '$api/Order';
import type { OrderCommentPage } from '$api/OrderCommentPage';
import {
	createClient,
	createOrder,
	fetchClient,
	fetchOrder,
	fetchPayments,
	statusId,
	uniq,
	uniqPhone
} from './support/api';
import { orderPanel } from './support/ui';

const screen = { width: 360, height: 720 };
test.use({ viewport: screen, screen, hasTouch: true });

const orderRow = (page: Page, id: number) =>
	page.getByRole('button', { name: new RegExp(`№ ${id}(?!\\d)`) });

async function fitsScreen(page: Page) {
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
		screen.width
	);
}

test('С нижней панели можно принять устройство нового клиента', async ({ page, request }) => {
	const model = uniq('Модель');
	const name = uniq('Клиент');
	const phone = uniqPhone();
	await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=all`);
	const nav = page.getByRole('navigation', { name: 'Основная навигация' });
	await nav.getByRole('button', { name: /Принять/ }).tap();
	const form = page.getByRole('dialog', { name: 'Новый заказ' });
	await form.getByRole('combobox', { name: 'Телефон', exact: true }).fill(phone);
	await form.getByRole('combobox', { name: 'ФИО', exact: true }).fill(name);
	await form.getByRole('combobox', { name: /^Тип устройства/ }).fill('Смартфон');
	await form.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
	await form.getByRole('combobox', { name: /^Модель/ }).fill(model);
	await form.getByRole('textbox', { name: /^Неисправность/ }).fill('Не заряжается');
	// При переходе между полями с клавиатуры нет нажатия снаружи списка.
	// Подсказки устройства не должны перекрывать кнопку приёма.
	await expect(form.getByRole('combobox', { expanded: true })).toHaveCount(0);
	await fitsScreen(page);
	const created = page.waitForResponse(
		(r) => r.request().method() === 'POST' && r.url().endsWith('/api/v1/orders')
	);
	await form.getByRole('button', { name: /^Принять/ }).tap();
	const order: Order = await (await created).json();
	await expect(form).toBeHidden();
	await expect(orderRow(page, order.id)).toContainText(model);
	const saved = await fetchOrder(request, order.id);
	expect(saved.model).toBe(model);
	expect(saved.malfunction).toBe('Не заряжается');
	const client = await fetchClient(request, saved.client_id);
	expect(client.full_name).toBe(name);
	expect(client.phones[0]?.phone).toBe(phone.replace(/\D/g, ''));
});

test('Из списка доступны звонок, смена статуса, комментарий в карточке и выдача', async ({
	page,
	request
}) => {
	const model = uniq('Модель');
	const phone = uniqPhone();
	const order = await createOrder(request, {
		model,
		phone,
		master: uniq('Мастер'),
		status_id: await statusId(request, 'Диагностика')
	});
	await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=all`);
	await expect(orderRow(page, order.id)).toContainText(model);
	await fitsScreen(page);
	await orderRow(page, order.id).tap();
	const panel = orderPanel(page, order.id);
	const call = panel.getByRole('link', { name: /Позвонить/ });
	await expect(call).toBeInViewport();
	await expect(call).toHaveAttribute('href', `tel:${phone}`);
	const status = panel.getByRole('button', { name: /^Статус/ });
	await status.tap();
	const picker = page.getByRole('dialog', { name: 'Статус' });
	await picker.getByRole('button', { name: 'Готов', exact: true }).tap();
	await expect(status).toContainText('Готов');
	await expect
		.poll(async () => (await fetchOrder(request, order.id)).status_id)
		.toBe(await statusId(request, 'Готов'));

	await panel.getByRole('button', { name: 'Ещё действия' }).tap();
	await page.getByRole('menuitem', { name: 'Открыть карточку' }).tap();
	const card = page.getByRole('main');
	await expect(card.getByRole('heading', { name: `№ ${order.id}`, level: 1 })).toBeVisible();
	const notes = card.getByRole('region', { name: 'Комментарии мастеров', exact: true });
	const note = uniq('Проверено');
	await notes.getByRole('textbox', { name: 'Новая запись' }).fill(note);
	await notes.getByRole('button', { name: 'Добавить запись' }).tap();
	await expect(notes.getByRole('listitem')).toContainText(note);
	await fitsScreen(page);
	const comments: OrderCommentPage = await (
		await request.get(`/api/v1/orders/${order.id}/comments`)
	).json();
	expect(comments.items[0]?.body).toBe(note);

	await card.getByRole('button', { name: /^Выдать/ }).tap();
	const issue = page.getByRole('dialog', { name: `Выдача заказа № ${order.id}` });
	await issue.getByRole('textbox', { name: /^Выполненные работы/ }).fill('Чистка');
	const price = issue.getByRole('textbox', { name: /^Базовая цена/ });
	await price.tap();
	await price.fill('3500');
	await fitsScreen(page);
	await expect(issue.getByRole('button', { name: 'Назад', exact: true })).toBeInViewport();
	for (const name of ['Выдать без печати', 'Выдать и напечатать']) {
		const action = issue.getByRole('button', { name, exact: true });
		await expect(action).toBeInViewport({ ratio: 0.99 });
		await expect(action).toHaveText(name);
		const label = action.getByText(name, { exact: true });
		expect(await label.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	}
	await expect(issue.getByRole('textbox', { name: 'Платит сейчас' })).toHaveValue(/^3\s500$/);
	await issue.getByRole('button', { name: 'Из справочника' }).tap();
	const works = page.getByRole('dialog', { name: 'Типовые работы' });
	await expect(works.getByRole('button', { name: 'Чистка', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await works.getByRole('button', { name: 'Готово' }).tap();
	await expect(works).toBeHidden();
	await issue.getByRole('button', { name: 'Без оплаты' }).tap();
	await issue.getByRole('button', { name: 'Выдать без печати' }).tap();
	const debt = page.getByRole('alertdialog', { name: 'Выдать заказ в долг?' });
	await expect(debt).toContainText('Долг клиента 3 500 ₽');
	await debt.getByRole('button', { name: 'Вернуться к оплате' }).tap();
	await issue.getByRole('button', { name: 'Вся сумма' }).tap();
	await expect(issue.getByRole('button', { name: 'Выдать без печати' })).toBeDisabled();
	await issue.getByRole('radio', { name: 'Наличные' }).tap();
	await fitsScreen(page);
	const documents: string[] = [];
	page.on('request', (r) => {
		const path = new URL(r.url()).pathname;
		if (path.startsWith(`/api/v1/orders/${order.id}/documents/`)) documents.push(path);
	});
	await issue.getByRole('button', { name: 'Выдать без печати', exact: true }).tap();
	await expect(issue).toBeHidden();
	const issued = await fetchOrder(request, order.id);
	expect(issued.status_id).toBe(await statusId(request, 'Выдан'));
	expect(issued.issued_at).not.toBeNull();
	expect(issued.work_done).toBe('Чистка');
	expect(issued.final_price).toBe(350000);
	expect(await fetchPayments(request, order.id)).toMatchObject({
		prepayment: 0,
		paid: 350000,
		payments: [{ stage: 'at_issue', amount: 350000 }]
	});
	await expect(page.getByRole('dialog', { name: /^Акт выдачи/ })).toHaveCount(0);
	expect(documents).toEqual([]);
});

test('Длинная модель оставляет доступными поля и кнопки выдачи на телефоне', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 320, height: 568 });
	await page.addInitScript(() =>
		localStorage.setItem(
			'mw.prefs',
			JSON.stringify({ v: 2, theme: 'dark', scale: 1.25, density: 'comfortable' })
		)
	);
	const model = uniq('W'.repeat(60) + ' Тестовая модель'.repeat(30));
	const { id } = await createOrder(request, { model, status_id: await statusId(request, 'Готов') });
	await page.goto(`/orders/${id}`);
	await page
		.getByRole('main')
		.getByRole('button', { name: /^Выдать/ })
		.tap();
	const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
	await expect(issue).toBeVisible();
	await expect(issue.getByRole('combobox', { name: 'Результат' })).toBeInViewport({ ratio: 0.99 });
	await expect(issue.getByRole('button', { name: 'Выдать без печати' })).toBeInViewport({
		ratio: 0.99
	});
	expect(await issue.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
});

test('«Объединить с…» сохраняет оба телефона и оба заказа', async ({ page, request }) => {
	const a = await createClient(request, { full_name: uniq('Первый') });
	const b = await createClient(request, { full_name: uniq('Второй') });
	const first = await createOrder(request, { client: { existing: a.id }, model: uniq('А') });
	const second = await createOrder(request, { client: { existing: b.id }, model: uniq('Б') });
	await page.goto(`/clients?q=${encodeURIComponent(a.full_name)}`);
	await page.getByRole('button', { name: new RegExp(`^${a.full_name}`) }).tap();
	const panel = page.getByRole('dialog', { name: a.full_name });
	await panel.getByRole('button', { name: 'Объединить с…' }).tap();
	const pick = page.getByRole('dialog', { name: 'Объединить с…' });
	await pick.getByRole('combobox', { name: 'Клиент' }).fill(b.full_name);
	await page.getByRole('option', { name: new RegExp(b.full_name) }).tap();
	await pick.getByRole('button', { name: 'Далее' }).tap();
	const merge = page.getByRole('dialog', { name: 'Объединение клиентов' });
	await expect(merge.getByRole('radio', { name: `Оставить клиента № ${a.id}` })).toBeChecked();
	await fitsScreen(page);
	await merge.getByRole('button', { name: 'Объединить', exact: true }).tap();
	await page.getByRole('alertdialog').getByRole('button', { name: 'Объединить' }).tap();
	await expect(page.getByRole('status', { name: 'Уведомления' })).toContainText(
		'Клиенты объединены'
	);
	const kept = await fetchClient(request, a.id);
	expect(kept.phones.map((p) => p.phone).sort()).toEqual(
		[...a.phones, ...b.phones].map((p) => p.phone).sort()
	);
	expect((await request.get(`/api/v1/clients/${b.id}`)).status()).toBe(404);
	expect((await fetchOrder(request, first.id)).client_id).toBe(a.id);
	expect((await fetchOrder(request, second.id)).client_id).toBe(a.id);
});

test('На узком экране можно исправить номер клиента и вернуться к приёму', async ({
	page,
	request
}) => {
	const marker = uniq('Проверка');
	const client = await createClient(request, { full_name: marker + ' Длинное имя и отчество' });
	const phone = uniqPhone();
	await page.goto('/orders');
	const nav = page.getByRole('navigation', { name: 'Основная навигация' });
	await nav.getByRole('button', { name: /Принять/ }).tap();
	const form = page.getByRole('dialog', { name: 'Новый заказ' });
	await form.getByRole('combobox', { name: 'ФИО', exact: true }).fill(marker);
	await page.getByRole('option').filter({ hasText: client.full_name }).tap();
	const edit = form.getByRole('button', { name: /Изменить данные клиента/ });
	await fitsScreen(page);
	await edit.tap();
	const card = page.getByRole('dialog', { name: 'Изменить данные клиента' });
	const number = card.getByRole('textbox', { name: 'Телефон', exact: true });
	await number.fill(phone);
	await fitsScreen(page);
	const back = card.getByRole('button', { name: 'Вернуться к приёму' });
	await expect(back).toBeInViewport();
	await back.tap();
	await expect(card).toBeHidden();
	await expect(edit).toContainText(client.full_name);
	expect((await fetchClient(request, client.id)).phones[0]?.phone).toBe(phone.slice(1));
});
