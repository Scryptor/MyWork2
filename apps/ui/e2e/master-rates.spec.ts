import { expect, test as base, type Route } from '@playwright/test';
import type { MasterRateHistory } from '$api/MasterRateHistory';
import { masterId, uniq, createOrder, patchOrder, statusId, issueOnCredit } from './support/api';
import { ownOrigin } from './support/fresh';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('masterRates', browserName))
});
test('общая и личная ставки, предупреждение о пересчёте и возврат к общей на телефоне', async ({
	page,
	request
}) => {
	const name = uniq('Мастер');
	const id = await masterId(request, name);
	const ready = await statusId(request, 'Готов');
	const relax = await request.patch('/api/v1/settings', { data: { issue_required: [] } });
	expect(relax.ok()).toBe(true);
	async function issueAt(time: string) {
		const order = await createOrder(request, { master_user_id: id, status_id: ready });
		const filled = await patchOrder(request, order.id, {
			final_price: 100_000,
			work_done: 'Ремонт'
		});
		await issueOnCredit(request, filled);
		return patchOrder(request, order.id, {
			received_at: '2025-12-01T10:00:00',
			issued_at: '2025-12-01T' + time
		});
	}
	const before = await issueAt('11:59:59');
	const after = await issueAt('12:00:00');
	const history = async (personal = true) => {
		const response = await request.get(
			'/api/v1/master-rates' + (personal ? '?master_user_id=' + id : '')
		);
		expect(response.ok()).toBe(true);
		return (await response.json()) as MasterRateHistory;
	};
	await page.goto('/settings/general');
	await page.getByRole('button', { name: 'История ставок' }).click();
	const common = page.getByRole('dialog', { name: 'Общая ставка' });
	const percent = common.getByRole('textbox', { name: 'Процент' });
	await percent.pressSequentially('37');
	await percent.blur();
	expect((await history(false)).rates).toHaveLength(0);
	await common.getByRole('button', { name: 'Сохранить ставку' }).click();
	await expect(common.getByText('Сейчас · 37 %')).toBeVisible();
	await common.getByRole('button', { name: 'Закрыть' }).click();
	await expect(page.getByRole('textbox', { name: 'Процент мастера' })).toHaveValue('37');
	expect((await history(false)).rates).toHaveLength(1);
	await page.setViewportSize({ width: 360, height: 720 });
	await page.goto('/settings/users');
	await page.getByRole('button', { name: 'Изменить: ' + name }).click();
	await page.getByRole('button', { name: 'Оплата мастеру' }).click();
	const dialog = page.getByRole('dialog', { name: 'Оплата мастеру' });
	await expect(dialog.getByText('Сейчас · 37 %')).toBeVisible();
	const save = dialog.getByRole('button', { name: 'Сохранить ставку' });
	const input = dialog.getByRole('textbox', { name: 'Процент' });
	const confirm = page.getByRole('alertdialog');
	for (const [rate, time] of [
		[40, '00:00'],
		[45, '12:00'],
		[0, '16:00']
	] as const) {
		await input.fill(String(rate));
		await dialog.getByRole('radio', { name: 'С даты' }).check();
		await dialog.getByRole('textbox', { name: 'Дата начала' }).fill('01.12.2025');
		await dialog.getByRole('textbox', { name: 'Время' }).fill(time);
		await save.click();
		await expect(confirm).toContainText('пересчитаются');
		if (rate === 45) {
			await confirm.getByRole('button', { name: 'Отмена' }).click();
			expect((await history()).current_percent).toBe(40);
			await save.click();
		}
		await confirm.getByRole('button', { name: 'Подтвердить' }).click();
		await expect(dialog.getByText('Сейчас · ' + rate + ' %')).toBeVisible();
	}
	expect((await history()).rates).toEqual([
		{ percent: 40, effective_at: '2025-12-01T00:00:00' },
		{ percent: 45, effective_at: '2025-12-01T12:00:00' },
		{ percent: 0, effective_at: '2025-12-01T16:00:00' }
	]);
	await dialog.getByRole('button', { name: 'Вернуть общую ставку' }).click();
	await confirm.getByRole('button', { name: 'Подтвердить' }).click();
	await expect(dialog.getByText('Сейчас · 37 %')).toBeVisible();
	expect((await history()).rates.at(-1)?.percent).toBeNull();
	expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	const report = '/reports?period=custom&from=2025-12-01&to=2025-12-01&m=' + id;
	await page.goto(report);
	const summary = page.getByRole('group', { name: 'Итоги' });
	await expect(summary).toContainText('Разные ставки');
	await expect(summary).toContainText('850 ₽');
	await page.goto(report + '&point=2025-12-01');
	const panel = page.getByRole('dialog', { name: /Выданные заказы за/ });
	await expect(panel).toContainText('850 ₽');
	await expect(
		panel.getByRole('button', { name: new RegExp('№ ' + before.id + ' ') })
	).toHaveAccessibleDescription(/Мастеру · 40 % 400\s₽/);
	await expect(
		panel.getByRole('button', { name: new RegExp('№ ' + after.id + ' ') })
	).toHaveAccessibleDescription(/Мастеру · 45 % 450\s₽/);
});

for (const open of [false, true]) {
	test(
		'после перевода часов назад ставка повторно вступает в силу при ' +
			(open ? 'открытой' : 'закрытой') +
			' истории',
		async ({ page, request }) => {
			const percent = open ? 72 : 71;
			const settings = '/api/v1/settings';
			const rates = '/api/v1/master-rates';
			const start = await request.patch(settings, { data: { timezone: 'Asia/Vladivostok' } });
			expect(start.ok()).toBe(true);
			// Навигация и запуск приложения не расходуют время до смены ставки.
			// Отправим первый запрос истории на настоящий сервер сразу после назначения.
			const initial = Promise.withResolvers<Route>();
			await page.route('**/api/v1/master-rates', (route) => initial.resolve(route), { times: 1 });
			await page.goto('/settings/general');
			const pending = await initial.promise;
			const zone = page.getByRole('combobox', { name: 'Часовой пояс' });
			await expect(zone).toBeVisible();
			const current = (await (await request.get(rates)).json()) as MasterRateHistory;
			// Через 10 секунд в Самаре. Во Владивостоке эта дата уже прошла.
			const at = new Date(Date.parse(current.now + 'Z') - 6 * 3600000 + 10_000)
				.toISOString()
				.slice(0, 19);
			const change = await request.put(rates, {
				data: { version: current.version, effective_at: at, percent, confirm_past: true }
			});
			expect(change.ok()).toBe(true);
			await pending.continue();
			const value = page.getByRole('textbox', { name: 'Процент мастера' });
			await expect(value).toHaveValue(String(percent));
			const release = Promise.withResolvers<void>();
			if (open) {
				await page.route('**/api/v1/settings', async (route) => {
					if (route.request().method() === 'PATCH') await release.promise;
					await route.continue();
				});
			}
			await zone.click();
			await page.getByRole('option', { name: 'Самара (UTC+04:00)', exact: true }).click();
			if (open) {
				const dialog = page.getByRole('dialog', { name: 'Общая ставка' });
				const draft = dialog.getByRole('textbox', { name: 'Процент' });
				const label = dialog.getByText('Сейчас · ' + percent + ' %');
				try {
					await page.getByRole('button', { name: 'История ставок' }).click();
					await expect(label).toBeVisible();
					await draft.fill('58');
				} finally {
					release.resolve();
				}
				await expect(dialog.getByText('Запланировано')).toBeVisible();
				await expect(label).toBeHidden();
				await expect(draft).toHaveValue('58');
				await expect(label).toBeVisible({ timeout: 15_000 });
				await expect(draft).toHaveValue('58');
			} else {
				await expect(value).not.toHaveValue(String(percent));
				await expect(value).toHaveValue(String(percent), { timeout: 15_000 });
			}
		}
	);
}
