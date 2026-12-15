import { parseDate } from '@internationalized/date';
import { expect, test, type Page } from '@playwright/test';
import type { AuditPage } from '$api/AuditPage';
import type { CurrentUser } from '$api/CurrentUser';
import type { ServerInfo } from '$api/ServerInfo';
import {
	createOrder,
	fetchOrder,
	fetchPayments,
	issueOnCredit,
	patchOrder,
	setStatus,
	statusId,
	uniq
} from './support/api';

const statuses = (page: Page) => page.getByRole('region', { name: 'Статусы и сроки' });
const editIntake = (page: Page) =>
	statuses(page).getByRole('button', { name: /Изменить дату и время.*Принят/ });
const save = (page: Page) => statuses(page).getByRole('button', { name: /Сохранить/ });
const hour = (page: Page) => statuses(page).getByRole('textbox', { name: 'Часы' });
const minute = (page: Page) => statuses(page).getByRole('textbox', { name: 'Минуты' });

test('в карточке меняются приём и одно событие, время оплаты и записи в журнале сохраняются', async ({
	page,
	request
}) => {
	const info: ServerInfo = await (await request.get('/api/v1/server-info')).json();
	const day = parseDate(info.server_time.slice(0, 10)).subtract({ days: 1 }).toString();
	const dotted = day.split('-').reverse().join('.');
	const o = await createOrder(request, {
		model: uniq('Сроки'),
		received_at: day + 'T09:10:35',
		prepayment: 12500,
		payment_time: '09:30:00',
		status_id: await statusId(request, 'Диагностика')
	});
	const ready = await setStatus(request, o.id, await statusId(request, 'Готов'));
	const historyUrl = `/api/v1/orders/${o.id}/history`;
	const initial: AuditPage = await (await request.get(historyUrl)).json();
	const transition = initial.items.find((e) => e.action === 'order.status_changed')!;
	const payment = await fetchPayments(request, o.id);
	await page.goto(`/orders/${o.id}`);
	const timeline = statuses(page);
	const history = page.getByRole('region', { name: 'История изменений' });
	await expect(timeline).toContainText('09:10');
	await editIntake(page).click();
	// Приём в день платежа допустим и после него. На следующий день уже нельзя.
	await timeline.getByRole('button', { name: 'Сегодня' }).click();
	await hour(page).fill('00');
	await minute(page).fill('00');
	await save(page).click();
	await expect(timeline).toContainText(`первого платежа от ${dotted}`);
	await timeline.getByRole('button', { name: 'Вчера' }).click();
	await hour(page).fill('10');
	await minute(page).fill('25');
	await minute(page).press('Enter');
	await expect(hour(page)).toBeHidden();
	await expect(timeline).toContainText('10:25');
	await expect(history).toContainText(`${dotted} 09:10 → ${dotted} 10:25`);

	await timeline.getByRole('button', { name: /Изменить дату и время.*Готов/ }).click();
	await timeline.getByRole('button', { name: 'Вчера' }).click();
	await hour(page).fill('10');
	await minute(page).fill('24');
	await save(page).click();
	await expect(timeline).toContainText(`предыдущего события (${dotted} 10:25)`);
	await hour(page).fill('19');
	await minute(page).fill('50');
	await save(page).click();
	await expect(hour(page)).toBeHidden();
	await expect(timeline).toContainText('19:50');
	const fresh = await fetchOrder(request, o.id);
	expect(fresh).toMatchObject({
		received_at: day + 'T10:25:00',
		status_id: ready.status_id,
		status_dates: [{ audit_id: transition.id, at: day + 'T19:50:00' }],
		version: ready.version + 2
	});
	expect((await fetchPayments(request, o.id)).payments).toEqual(payment.payments);
	await page.reload();
	await expect(timeline).toContainText('10:25');
	await expect(timeline).toContainText('19:50');
	await expect(
		history.getByRole('listitem').filter({ hasText: 'дата смены статуса' })
	).toContainText(`→ ${dotted} 19:50`);
	await expect(
		history.getByRole('listitem').filter({ hasText: `Заказ № ${o.id} принят` })
	).toContainText(dotted + ' 09:10');
	const refreshed: AuditPage = await (await request.get(historyUrl)).json();
	expect(refreshed.items.slice(2)).toEqual(initial.items);
});

test('правка на другой кассе требует нового выбора и не перезаписывается', async ({
	page,
	request
}) => {
	const o = await createOrder(request, {
		model: uniq('Конфликт дат'),
		received_at: '2024-01-03T10:24:36'
	});
	await page.goto(`/orders/${o.id}`);
	await editIntake(page).click();
	await hour(page).fill('11');
	const other = await patchOrder(request, o.id, { received_at: '2024-01-03T14:37:00' });
	await save(page).click();
	await expect(statuses(page)).toContainText('Заказ изменился');
	await expect(statuses(page)).toContainText('14:37');
	expect((await fetchOrder(request, o.id)).version).toBe(other.version);
	await editIntake(page).click();
	await expect(hour(page)).toHaveValue('14');
	await minute(page).fill('38');
	await save(page).click();
	await expect(statuses(page)).toContainText('14:38');
	expect((await fetchOrder(request, o.id)).received_at).toBe('2024-01-03T14:38:00');
});

test('после очистки даты можно поставить время выдачи в день приёма', async ({ page, request }) => {
	const order = await createOrder(request, {
		received_at: '2026-03-05T10:15:36',
		model: uniq('Дата выдачи'),
		master: uniq('Мастер'),
		status_id: await statusId(request, 'Готов')
	});
	const filled = await patchOrder(request, order.id, { work_done: 'Чистка', final_price: 100000 });
	await issueOnCredit(request, filled);
	const cleared = await patchOrder(request, order.id, { issued_at: null });
	await page.goto(`/orders/${order.id}`);
	await page.getByRole('button', { name: 'Изменить даты' }).click();
	const dates = page.getByRole('dialog', { name: 'Даты заказа' });
	await dates.getByRole('textbox', { name: 'Дата выдачи' }).fill('05.03.2026');
	await dates.getByRole('textbox', { name: 'Часы' }).click();
	await dates.getByRole('button', { name: 'Часы 19' }).click();
	await dates.getByRole('button', { name: 'Минуты 50' }).click();
	await dates.getByRole('button', { name: 'Сохранить' }).click();
	await expect(dates).toBeHidden();
	const saved = await fetchOrder(request, order.id);
	expect(saved.issued_at).toBe('2026-03-05T19:50:00');
	expect(saved.status_dates).toEqual(cleared.status_dates);
});

for (const missing of ['orders_edit', 'order_dates_edit']) {
	test(`без права ${missing} нет правки в карточке`, async ({ page, request }) => {
		const o = await createOrder(request, { model: uniq('Права на даты') });
		await setStatus(request, o.id, await statusId(request, 'Готов'));
		await page.route('**/api/v1/auth/me', async (route) => {
			const response = await route.fetch();
			const me: CurrentUser = await response.json();
			await route.fulfill({
				response,
				json: { ...me, permissions: me.permissions.filter((p) => p !== missing) }
			});
		});
		await page.goto(`/orders/${o.id}`);
		await expect(statuses(page)).toContainText('Готов');
		await expect(statuses(page).getByRole('button', { name: /Изменить дату и время/ })).toHaveCount(
			0
		);
		await expect(page.getByRole('button', { name: 'Изменить даты' })).toHaveCount(0);
	});
}

test.describe('Даты на телефоне', () => {
	test.use({ viewport: { width: 360, height: 740 }, hasTouch: true });

	test('отмена, выбор времени из сетки и сохранение на вкладке истории', async ({
		page,
		request
	}) => {
		const o = await createOrder(request, {
			model: uniq('Телефон'),
			received_at: '2024-01-03T10:24:36'
		});
		await page.goto(`/orders/${o.id}`);
		await page.getByRole('tab', { name: 'История' }).tap();
		await editIntake(page).tap();
		await minute(page).fill('20');
		await minute(page).press('Escape');
		await expect(statuses(page)).toContainText('10:24');
		await expect(hour(page)).toBeHidden();
		await editIntake(page).tap();
		await hour(page).tap();
		await statuses(page).getByRole('button', { name: 'Часы 19' }).tap();
		await statuses(page).getByRole('button', { name: 'Минуты 50' }).tap();
		await expect(statuses(page)).toBeVisible();
		expect(
			await statuses(page).evaluate((el) => el.scrollWidth - el.clientWidth)
		).toBeLessThanOrEqual(1);
		await save(page).tap();
		await expect(statuses(page)).toContainText('19:50');
		expect((await fetchOrder(request, o.id)).received_at).toBe('2024-01-03T19:50:00');
	});
});
