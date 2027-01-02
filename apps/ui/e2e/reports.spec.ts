import { statSync } from 'node:fs';
import {
	expect,
	test as base,
	type APIRequestContext,
	type Page,
	type PlaywrightWorkerArgs
} from '@playwright/test';
import type { OrderReport } from '$api/OrderReport';
import { captureClipboard, copied } from './support/clipboard';
import { createOrder, patchOrder, sessionToken, statusId, uniq } from './support/api';
import { downloadName } from './support/download';
import { adminOrigin } from './support/fresh';
import { mod, orderPanel, signInAdmin } from './support/ui';

// Через API создаём заказы А, Б и В из report_sums_issued_orders
// (crates/mw-core/tests/reports/reports.rs) с отдельной маркой. Проверяем сводку, таблицу,
// группировку, адрес страницы и файл Excel. У каждого браузера свой сервер, поскольку
// для выдачи заказа Б без мастера меняем настройку «Обязательно при выдаче».
const test = base.extend({
	baseURL: async ({ browserName }, use) => use(adminOrigin('reports', browserName))
});
test.use({ screen: { width: 1280, height: 720 }, viewport: { width: 1280, height: 720 } });

function periodButton(page: Page) {
	return page.getByRole('button', { name: /^Период/ });
}

async function openPeriod(page: Page) {
	await periodButton(page).click();
	const dialog = page.getByRole('dialog', { name: 'Период отчёта' });
	await expect(dialog).toBeVisible();
	return dialog;
}

async function selectPeriod(page: Page, name: string) {
	const dialog = await openPeriod(page);
	await dialog.getByRole('button', { name, exact: true }).click();
	await dialog.getByRole('button', { name: 'Применить' }).click();
	await expect(dialog).toBeHidden();
}

async function issue(api: APIRequestContext, id: number, version: number, paid = 0) {
	const issued = await api.post(`/api/v1/orders/${id}/issue?version=${version}`, {
		headers: { 'Content-Type': 'application/json' },
		data: { expected_paid: paid, settlement: { kind: 'collectible' } }
	});
	expect(issued.ok(), await issued.text()).toBe(true);
}

/** А: a master, a part of 2 × 50 ₽ and costs of 200 ₽, 1 000 ₽ with 100 ₽ off; Б: «Без ремонта», no master, 500 ₽; В: not issued. */
async function makeOrders(api: APIRequestContext, brand: string, master: string) {
	const ready = await statusId(api, 'Готов');
	const relaxed = await api.patch('/api/v1/settings', { data: { issue_required: [] } });
	expect(relaxed.ok(), await relaxed.text()).toBe(true);

	const item = await api.post('/api/v1/stock', {
		data: {
			name: `Дисплей ${uniq('Д')}`,
			device_type: '',
			part_type: '',
			brand: '',
			model: '',
			color: '',
			note: '',
			quantity: 10,
			price: 5_000,
			restock_threshold: 0
		}
	});
	expect(item.ok(), await item.text()).toBe(true);
	const stockId = ((await item.json()) as { id: number }).id;

	const a = await createOrder(api, { brand, master, status_id: ready });
	const part = await api.post(`/api/v1/orders/${a.id}/parts`, {
		data: { stock_item_id: stockId, quantity: 2, request_key: uniq('k') }
	});
	expect(part.ok(), await part.text()).toBe(true);
	const filledA = await patchOrder(api, a.id, {
		final_price: 100_000,
		discount: 10_000,
		extra_costs: 20_000,
		work_done: 'Замена дисплея'
	});
	await issue(api, a.id, filledA.version);

	const b = await createOrder(api, { brand, status_id: ready });
	const filledB = await patchOrder(api, b.id, { final_price: 50_000, work_done: 'Без ремонта' });
	await issue(api, b.id, filledB.version);

	const c = await createOrder(api, { brand, status_id: ready });
	await patchOrder(api, c.id, { final_price: 70_000 });
	return { a: a.id, b: b.id };
}

/** A sum of kopecks as the screen writes it («1 400 ₽»); the spaces are any of the white ones. */
function money(kopecks: number): RegExp {
	const rub = Math.floor(Math.abs(kopecks) / 100);
	const frac = Math.abs(kopecks) % 100;
	const whole = String(rub).replace(/\B(?=(\d{3})+(?!\d))/g, '\\s');
	return new RegExp(
		`^${kopecks < 0 ? '−' : ''}${whole}${frac ? `,${String(frac).padStart(2, '0')}` : ''}\\s₽$`
	);
}

async function withOrders(
	page: Page,
	playwright: PlaywrightWorkerArgs['playwright'],
	run: (
		api: APIRequestContext,
		brand: string,
		master: string,
		orders: { a: number; b: number }
	) => Promise<void>
) {
	await signInAdmin(page);
	const token = await sessionToken(page);
	const api = await playwright.request.newContext({
		baseURL: adminOrigin('reports', test.info().project.name),
		extraHTTPHeaders: token ? { Authorization: `Bearer ${token}` } : {}
	});
	try {
		const brand = uniq('Бренд');
		const master = uniq('Мастер');
		const orders = await makeOrders(api, brand, master);
		await run(api, brand, master, orders);
	} finally {
		await api.dispose();
	}
}

test('the report counts the issued orders: tiles, table, grouping, address and file', async ({
	page,
	playwright
}) => {
	await withOrders(page, playwright, async (api, brand, master) => {
		await page.goto('/orders');
		await page
			.getByRole('navigation', { name: 'Разделы' })
			.getByRole('link', { name: /^Отчёты/ })
			.click();
		await expect(page).toHaveURL(/\/reports/);

		await selectPeriod(page, 'Всё время');
		await page.getByRole('button', { name: /^Ещё фильтры/ }).click();
		await page.getByRole('combobox', { name: /^Бренд/ }).fill(brand);
		await page.getByRole('combobox', { name: /^Бренд/ }).press('Enter');
		await expect(page).toHaveURL(/period=all/);
		await expect(page).toHaveURL(/b=/);

		// The numbers the server counted (the master's percent is the setting of the base).
		const sums = (await (
			await api.get(`/api/v1/reports/orders?brand=${encodeURIComponent(brand)}`)
		).json()) as OrderReport;
		expect(sums.totals.orders).toBe(2);

		const tiles = page.getByRole('group', { name: 'Итоги' });
		const metric = (name: string) => tiles.getByRole('group', { name, exact: true });
		await expect(page.getByRole('group', { name: 'Выдано заказов' })).toHaveText(
			/2.*без ремонта: 1/
		);
		await expect(metric('Мастерской').getByRole('definition')).toHaveText([
			money(sums.totals.workshop),
			'до общих расходов'
		]);
		await expect(page.getByRole('button', { name: 'Показать все заказы' })).toBeVisible();
		await expect(page.getByRole('button', { name: /Итог за период/ })).toHaveCount(0);
		await expect(metric('Выручка').getByRole('definition')).toHaveText([
			money(140_000),
			'скидки: 100 ₽'
		]);
		await expect(metric('Затраты').getByText(money(30_000), { exact: true })).toBeVisible();
		await expect(metric('Прибыль').getByText(money(110_000), { exact: true })).toBeVisible();
		await expect(metric('Оплата мастерам').getByRole('definition')).toHaveText([
			money(sums.totals.master_pay),
			`Ставка мастера · ${sums.master_percent} %`
		]);

		const table = page.getByRole('table', { name: 'Итоги по группам' });
		await expect(table.getByRole('row')).toHaveCount(4);
		await expect(table.getByRole('row', { name: new RegExp(master) })).toBeVisible();
		await expect(table.getByRole('row', { name: /Без мастера/ })).toBeVisible();
		const total = table.getByRole('row', { name: /Итого/ });
		await expect(total).toBeVisible();
		await expect(total.getByRole('cell').nth(0)).toHaveText('2');
		await total.focus();
		await expect(total).toBeFocused();
		await page.keyboard.press('Shift+F10');
		await expect(page.getByRole('menuitem', { name: 'Скопировать строку' })).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(total).toBeFocused();

		// И живой график, и подписи должны перекрашиваться вместе с приложением.
		const chart = page.getByRole('img', { name: 'Динамика по месяцам' });
		for (const theme of ['dark', 'light'] as const) {
			await page.emulateMedia({ colorScheme: theme });
			await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
			await expect
				.poll(() =>
					chart.evaluate((el) => {
						const style = getComputedStyle(el);
						const painted = Array.from(el.querySelectorAll('svg path'), (path) =>
							path.getAttribute('fill')?.toLowerCase()
						);
						return ['--chart-2', '--chart-3'].every((token) =>
							painted.includes(style.getPropertyValue(token).trim().toLowerCase())
						);
					})
				)
				.toBe(true);
		}

		await page.getByRole('radio', { name: 'Бренды', exact: true }).click();
		await expect(page).toHaveURL(/by=brand/);
		await expect(table.getByRole('row')).toHaveCount(3);
		await expect(table.getByRole('row', { name: new RegExp(brand) })).toBeVisible();

		// The address holds the whole view: a reload shows the same.
		await expect(page).toHaveURL(/period=all/);
		await page.reload();
		await expect(periodButton(page)).toContainText('Всё время');
		await page.getByRole('button', { name: /^Ещё фильтры/ }).click();
		await expect(page.getByRole('combobox', { name: /^Бренд/ })).toHaveValue(brand);
		await expect(page.getByRole('radio', { name: 'Бренды', exact: true })).toBeChecked();
		await expect(
			page
				.getByRole('table', { name: 'Итоги по группам' })
				.getByRole('row', { name: new RegExp(brand) })
		).toBeVisible();

		const [download] = await Promise.all([
			page.waitForEvent('download'),
			page.getByRole('button', { name: 'В Excel' }).click()
		]);
		expect(downloadName(download)).toBe('Отчёт по заказам за всё время.xlsx');
		const path = await download.path();
		expect(statSync(path).size).toBeGreaterThan(0);
	});
});

test('итог мастерской сохраняет резерв и долю, не меняет оплату заказов и доступен на телефоне', async ({
	page,
	playwright
}) => {
	await withOrders(page, playwright, async (api) => {
		await page.goto('/reports?period=today');
		const expand = page.getByRole('button', { name: /Итог за период/ });
		await expect(expand).toHaveAttribute('aria-expanded', 'false');
		const current = async () =>
			(await (await api.get('/api/v1/reports/orders')).json()) as OrderReport;
		const before = await current();
		const saved = before.finance!.history!;
		try {
			await expand.click();
			await page.getByRole('button', { name: 'Добавить резерв' }).click();
			await page.getByLabel('Название резерва').fill('Аренда');
			await page.getByLabel('Сумма резерва').fill('100');
			await page.getByRole('radio', { name: 'По долям' }).check();
			await page.getByRole('combobox', { name: 'Участник 1' }).fill('Алексей');
			await page.getByLabel('Доля 1').fill('40');
			await expect(page.getByRole('button', { name: 'В Excel' })).toBeDisabled();
			const save = page.getByRole('button', { name: 'Сохранить расчёт' });
			await expect(save).toBeEnabled();
			expect((await current()).finance?.history).toEqual(saved);
			const release = Promise.withResolvers<void>();
			await page.route('**/api/v1/reports/orders/finance', async (route) => {
				await release.promise;
				await route.continue();
			});
			const cancel = page.getByRole('button', { name: 'Отменить', exact: true });
			const savedResponse = page.waitForResponse(
				(response) =>
					response.request().method() === 'PUT' &&
					response.url().endsWith('/reports/orders/finance')
			);
			try {
				await save.click();
				await expect(cancel).toBeDisabled();
				await page.getByRole('radio', { name: 'Бренды', exact: true }).click();
				await expect(page.getByRole('alertdialog')).toHaveCount(0);
				await expect(page.getByRole('radio', { name: 'Мастера', exact: true })).toBeChecked();
				await page.getByRole('link', { name: 'Клиенты' }).click();
				await expect(page.getByRole('alertdialog')).toHaveCount(0);
				await expect(cancel).toBeVisible();
			} finally {
				release.resolve();
				await savedResponse;
			}
			await expect(cancel).toHaveCount(0);
			await expect(page.getByRole('button', { name: 'В Excel' })).toBeEnabled();
			const after = await current();
			expect(after.totals.master_pay).toEqual(before.totals.master_pay);
			expect(after.finance?.history?.version).toBe(saved.version + 1);
			const p = after.finance!.periods.at(-1)!;
			expect(p.expenses).toBe(10000);
			expect(p.paid).toBe(Math.round((p.profit - 10000) * 0.4));
			expect(p.workshop).toBe(p.profit - 10000 - p.paid);
			await page.reload();
			await expect(page.getByRole('radio', { name: 'По долям' })).toBeChecked();
			await expect(page.getByRole('button', { name: 'Изменить резерв «Аренда»' })).toBeVisible();
			await expect(page.getByRole('columnheader', { name: 'Мастеру' })).toHaveCount(0);
			await expect(expand.getByText(money(p.workshop))).toBeVisible();
			await page.setViewportSize({ width: 390, height: 844 });
			await expect(page.getByRole('button', { name: 'Добавить участника' })).toBeVisible();
			await expect
				.poll(() => expand.evaluate((el) => el.getBoundingClientRect().right <= window.innerWidth))
				.toBe(true);
			await page.getByRole('button', { name: 'Добавить участника' }).click();
			await page.getByRole('combobox', { name: 'Участник 2' }).fill('Ольга');
			await page.getByLabel('Доля 2').fill('60');
			await expect(save).toBeEnabled();
			await expect(expand.getByText(money(0))).toBeVisible();
			await page.getByRole('button', { name: 'Отменить', exact: true }).click();
			await expect(expand.getByText(money(p.workshop))).toBeVisible();
		} finally {
			const version = (await current()).finance!.history!.version;
			if (version !== saved.version) {
				const res = await api.put('/api/v1/reports/orders/finance', {
					data: { history: { ...saved, version }, confirm_past: true }
				});
				expect(res.ok(), await res.text()).toBe(true);
			}
		}
	});
});

test('изменение долей на другом рабочем месте обновляет отчёт и сохраняет местный черновик до решения', async ({
	page,
	playwright
}) => {
	await withOrders(page, playwright, async (api) => {
		const path = '/api/v1/reports/orders';
		const current = async () =>
			((await (await api.get(path)).json()) as OrderReport).finance!.history!;
		const saved = await current();
		const info = (await (await api.get('/api/v1/server-info')).json()) as { server_time: string };
		const day = info.server_time.slice(0, 10);
		async function change(bps: number) {
			const res = await api.put(path + '/finance', {
				data: {
					history: {
						...(await current()),
						rules: [
							{ start: day, mode: 'shares', categories: [], participants: [{ name: 'Смена', bps }] }
						]
					},
					confirm_past: true
				}
			});
			expect(res.ok(), await res.text()).toBe(true);
		}
		await page.goto('/reports?period=today');
		await page.getByRole('button', { name: /Итог за период/ }).click();
		const input = page.getByLabel('Доля 1');
		try {
			await change(4000);
			await expect(page.getByRole('combobox', { name: 'Участник 1' })).toHaveValue('Смена');
			await expect(input).toHaveValue(/^40/);
			await input.fill('25');
			const save = page.getByRole('button', { name: 'Сохранить расчёт' });
			await expect(save).toBeEnabled();
			await change(6500);
			const reload = page.getByRole('button', { name: 'Обновить отчёт' });
			await expect(reload).toBeVisible();
			await expect(input).toHaveValue(/^25/);
			await expect(save).toBeDisabled();
			await reload.click();
			await expect(input).toHaveValue(/^65/);
			await expect(save).toHaveCount(0);
		} finally {
			const version = (await current()).version;
			if (version !== saved.version) {
				const res = await api.put(path + '/finance', {
					data: { history: { ...saved, version }, confirm_past: true }
				});
				expect(res.ok(), await res.text()).toBe(true);
			}
		}
	});
});

test('переход из отчёта через меню и назад требует решения по черновику', async ({ page }) => {
	await signInAdmin(page);
	await page.goto('/clients');
	await page.getByRole('link', { name: /^Отчёты/ }).click();
	await page.getByRole('button', { name: /Итог за период/ }).click();
	await page.getByRole('button', { name: 'Добавить резерв' }).click();
	const reserve = page.getByLabel('Название резерва');
	await reserve.fill('Аренда');
	const dialog = page.getByRole('alertdialog', { name: 'Отменить изменения расчёта?' });
	await page.getByRole('link', { name: 'Клиенты' }).click();
	await dialog.getByRole('button', { name: 'Отмена', exact: true }).click({ timeout: 3000 });
	await expect(reserve).toHaveValue('Аренда');
	await page.evaluate(() => history.back());
	await dialog
		.getByRole('button', { name: 'Отменить изменения', exact: true })
		.click({ timeout: 3000 });
	await expect(page).toHaveURL(/\/clients/);
});

test('при смене группировки предпросмотр не переходит в новый отчёт', async ({
	page,
	playwright
}) => {
	await withOrders(page, playwright, async (api) => {
		await page.goto('/reports?period=today');
		const expand = page.getByRole('button', { name: /Итог за период/ });
		await expand.click();
		await page.getByRole('radio', { name: 'По долям' }).check();
		await page.getByRole('combobox', { name: 'Участник 1' }).fill('Проверка');
		await page.getByLabel('Доля 1').fill('40');
		await expect(page.getByRole('button', { name: 'Сохранить расчёт' })).toBeEnabled();
		const brands = page.getByRole('radio', { name: 'Бренды', exact: true });
		await brands.click();
		const dialog = page.getByRole('alertdialog', { name: 'Отменить изменения расчёта?' });
		await dialog.getByRole('button', { name: 'Отмена', exact: true }).click();
		await expect(page.getByRole('radio', { name: 'По долям' })).toBeChecked();
		await expect(page.getByRole('radio', { name: 'Мастера', exact: true })).toBeChecked();
		const refresh = Promise.withResolvers<void>();
		let copied = false;
		await page.route('**/api/v1/reports/orders?*', async (route) => {
			if (route.request().url().includes('group_by=brand')) await refresh.promise;
			await route.continue();
		});
		page.on('request', (req) => {
			if (req.url().includes('finance/preview') && req.url().includes('group_by=brand'))
				copied = true;
		});
		try {
			await brands.click();
			await dialog.getByRole('button', { name: 'Отменить изменения', exact: true }).click();
			await expect(page).toHaveURL(/by=brand/);
			await expect(expand).toHaveCount(0, { timeout: 1500 });
		} finally {
			refresh.resolve();
		}
		await expect(expand).toBeVisible();
		await expect(page.getByRole('radio', { name: 'По заказам' })).toBeChecked();
		expect(copied).toBe(false);
		const report = (await (await api.get('/api/v1/reports/orders')).json()) as OrderReport;
		expect(report.finance?.history?.rules).toEqual([]);
	});
});

test('выбор дат между двумя месяцами применяется одним действием и переживает перезагрузку', async ({
	page
}) => {
	await signInAdmin(page);
	const original = '/reports?period=custom&from=2026-11-29&to=2026-12-05';
	await page.goto(original);
	const dialog = await openPeriod(page);
	await expect(dialog.getByRole('textbox', { name: 'С', exact: true })).toHaveValue('29.11.2026');
	await expect(dialog.getByRole('textbox', { name: 'По', exact: true })).toHaveValue('05.12.2026');
	await dialog.getByRole('button', { name: /30 ноября 2026/i }).click();
	await dialog.getByRole('button', { name: /\b4 декабря 2026/i }).click();
	await expect(dialog.getByText('5 дней', { exact: true })).toBeVisible();
	await expect(page).toHaveURL(original);
	const refreshed = page.waitForRequest((req) => {
		const url = new URL(req.url());
		return (
			url.pathname === '/api/v1/reports/orders' &&
			url.searchParams.get('from') === '2026-11-30' &&
			url.searchParams.get('to') === '2026-12-04'
		);
	});
	await dialog.getByRole('button', { name: 'Применить' }).click();
	await refreshed;
	await expect(page).toHaveURL('/reports?period=custom&from=2026-11-30&to=2026-12-04');
	await page.reload();
	await openPeriod(page);
	await expect(dialog.getByRole('textbox', { name: 'С', exact: true })).toHaveValue('30.11.2026');
	await expect(dialog.getByRole('textbox', { name: 'По', exact: true })).toHaveValue('04.12.2026');
	await dialog.getByRole('button', { name: 'Последние 30 дней', exact: true }).click();
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(periodButton(page)).toBeFocused();
	await expect(page).toHaveURL('/reports?period=custom&from=2026-11-30&to=2026-12-04');
});

test('на узком экране можно исправить дату вручную, отменить правку и применить готовый период', async ({
	page
}) => {
	await signInAdmin(page);
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/reports?period=custom&from=2026-02-01');
	const dialog = await openPeriod(page);
	const end = dialog.getByRole('textbox', { name: 'По', exact: true });
	const apply = dialog.getByRole('button', { name: 'Применить' });
	await expect(end).toHaveValue('');
	await end.fill('31.02.2026');
	await end.press('Tab');
	await expect(apply).toBeDisabled();
	await end.fill('28.02.2026');
	await expect(apply).toBeEnabled();
	await dialog.getByRole('button', { name: 'Отмена' }).click();
	await expect(page).toHaveURL('/reports?period=custom&from=2026-02-01');
	await openPeriod(page);
	await expect(end).toHaveValue('');
	await dialog.getByRole('button', { name: 'Последние 7 дней', exact: true }).click();
	await expect(dialog.getByText('7 дней', { exact: true })).toBeVisible();
	await expect(apply).toBeInViewport();
	await apply.click();
	await expect(page).toHaveURL('/reports?period=last_7');
	await expect(periodButton(page)).toContainText('Последние 7 дней');
});

test('столбик открывает состав выручки с возвратом из заказа', async ({ page, playwright }) => {
	await captureClipboard(page);
	await withOrders(page, playwright, async (api, brand, _master, { a }) => {
		// Проверяем сверку сумм при открытии состава. События ready и изменения заказа
		// иначе могут обновить отчёт до клика или заменить столбик под курсором.
		await page.routeWebSocket('**/api/v1/orders/events*', () => {});
		await page.goto('/reports?period=all&b=' + encodeURIComponent(brand));
		const chart = page.getByRole('img', { name: 'Динамика по месяцам' });
		// Подсветка ECharts меняет цвет столбика. У сетки нет заливки, у метки выручки есть transform.
		const bar = chart.locator('svg path[fill]:not([fill="none"]):not([transform])').first();
		await bar.hover();
		await expect(chart.getByText(/^Выручка:/)).toBeVisible();
		const panel = page.getByRole('dialog', { name: /^Выданные заказы за/ });
		await expect(panel).toBeHidden();
		// Пока отчёт был открыт, на другом рабочем месте поправили цену заказа.
		await patchOrder(api, a, { final_price: 110_000 });
		const totals = page.getByRole('group', { name: 'Итоги' });
		await expect(totals.getByText(money(140_000))).toBeVisible();
		await bar.click();
		await expect(panel).toBeVisible();
		await expect(panel.getByText(money(150_000))).toBeVisible();
		await expect(totals.getByText(money(150_000))).toBeVisible();
		await expect(panel.getByText('Замена дисплея', { exact: false })).toBeVisible();
		await expect(panel.getByText('Без ремонта', { exact: false })).toBeVisible();
		const orders = panel.getByRole('button', { name: /№/ });
		await expect(orders).toHaveCount(2);
		// В Chromium событие прокрутки к видимой кнопке иногда приходит уже после ПКМ.
		const work = panel.getByText('Замена дисплея', { exact: true });
		const copyCell = page.getByRole('menuitem', { name: 'Скопировать значение ячейки' });
		await work.click({ button: 'right' });
		await copyCell.click();
		await expect.poll(() => copied(page)).toBe('Замена дисплея');
		await work.click({ button: 'right' });
		await expect(copyCell).toBeVisible();
		// А вот реальное смещение в прокручиваемой панели закрывает контекстное меню.
		await panel.getByRole('list').evaluate((list) => {
			const view = list.parentElement!;
			view.scrollTop = view.scrollTop ? 0 : view.scrollHeight;
		});
		await expect(copyCell).toBeHidden();
		await orders.first().click();
		const card = page.getByRole('dialog', { name: /^№/ });
		await expect(card).toBeVisible();
		await card.getByRole('link', { name: /К заказам за/ }).click();
		await expect(card).toBeHidden();
		await expect(orders.first()).toBeFocused();
		await orders.last().click();
		await expect(card).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(card).toBeHidden();
		await expect(orders.last()).toBeFocused();
		await page.keyboard.press('Escape');
		await expect(panel).toBeHidden();
	});
});

test('другой день можно выбрать, пока открыта карточка заказа', async ({ page, playwright }) => {
	await withOrders(page, playwright, async (api, brand, _master, { a, b }) => {
		await patchOrder(api, a, {
			received_at: '2026-11-01T09:00:00',
			issued_at: '2026-11-01T10:00:00'
		});
		await patchOrder(api, b, {
			received_at: '2026-11-03T09:00:00',
			issued_at: '2026-11-03T10:00:00'
		});
		await page.goto(
			'/reports?period=custom&from=2026-11-01&to=2026-11-04&b=' + encodeURIComponent(brand)
		);
		await page.getByRole('button', { name: 'Выданные заказы · 03.11' }).click();
		const panel = page.getByRole('dialog', { name: /^Выданные заказы за/ });
		await panel.getByRole('button', { name: new RegExp(`№ ${b}\\b`) }).click();
		const card = page.getByRole('dialog', { name: /^№/ });
		await expect(card).toBeVisible();
		await page.getByRole('button', { name: 'Выданные заказы · 01.11' }).click();
		await expect(card).toBeHidden();
		await expect(panel).toHaveAccessibleName('Выданные заказы за 1 ноября 2026');
		await expect(panel.getByRole('button', { name: new RegExp(`№ ${a}\\b`) })).toBeVisible();
	});
});

test.describe('отчёт на телефоне', () => {
	test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });
	test('тап по дате открывает заказ с нулевой выручкой', async ({ page, playwright }) => {
		await withOrders(page, playwright, async (api, brand, _master, { b }) => {
			await patchOrder(api, b, {
				received_at: '2026-10-11T09:00:00',
				issued_at: '2026-10-11T12:00:00',
				final_price: 0
			});
			await page.goto(
				'/reports?period=custom&from=2026-10-11&to=2026-10-11&b=' + encodeURIComponent(brand)
			);
			await page.getByRole('button', { name: 'Выданные заказы · 11.10' }).tap();
			const panel = page.getByRole('dialog', { name: 'Выданные заказы за 11 октября 2026' });
			await expect(panel.getByText('Без ремонта', { exact: true })).toBeInViewport();
			await expect(panel.getByRole('button', { name: new RegExp(`№ ${b}\\b`) })).toBeVisible();
		});
	});
});

test('the transfers tab counts a move between two points and opens the order', async ({
	page,
	playwright
}) => {
	await signInAdmin(page);
	const token = await sessionToken(page);
	const api = await playwright.request.newContext({
		baseURL: adminOrigin('reports', test.info().project.name),
		extraHTTPHeaders: token ? { Authorization: `Bearer ${token}` } : {}
	});
	try {
		const point = async (name: string) => {
			const made = await api.post('/api/v1/service-points', { data: { name } });
			expect(made.ok(), await made.text()).toBe(true);
			return ((await made.json()) as { id: number }).id;
		};
		const first = uniq('Точка');
		const second = uniq('Точка');
		const firstId = await point(first);
		const secondId = await point(second);
		const order = await createOrder(api, { service_point_id: firstId });
		await patchOrder(api, order.id, { service_point_id: secondId });

		// A whole load: the points made above are in the catalogs.
		await page.goto('/reports');
		await page.getByRole('tab', { name: 'Перемещения' }).click();
		await expect(page).toHaveURL(/tab=moves/);
		await selectPeriod(page, 'Всё время');
		await page.getByRole('combobox', { name: 'Точка', exact: true }).click();
		await page.getByRole('option', { name: first }).click();
		await expect(page).toHaveURL(/period=all/);
		await expect(page).toHaveURL(/p=/);

		// The orders' own filters are not on this tab.
		await expect(page.getByRole('combobox', { name: /^Бренд/ })).toHaveCount(0);

		const routes = page.getByRole('table', { name: 'Маршруты' });
		const route = routes.getByRole('row', { name: new RegExp(`${first} → ${second}`) });
		await expect(route).toBeVisible();
		await expect(route.getByRole('cell')).toHaveText('1');

		const list = page.getByRole('table', { name: 'Перемещения' });
		await list.getByRole('button', { name: `№ ${order.id}` }).click();
		await expect(orderPanel(page, order.id)).toBeVisible();

		// The tab stays in the address while the panel is open.
		await expect(page).toHaveURL(/tab=moves/);
		await patchOrder(api, order.id, { service_point_id: firstId });
		await page.keyboard.press('Escape');
		await expect(
			routes.getByRole('row', { name: new RegExp(second + ' → ' + first) })
		).toBeVisible();
	} finally {
		await api.dispose();
	}
});

test('поступления обновляются после закрытия заказа', async ({ page, playwright }) => {
	await signInAdmin(page);
	const token = await sessionToken(page);
	const api = await playwright.request.newContext({
		baseURL: adminOrigin('reports', test.info().project.name),
		extraHTTPHeaders: token ? { Authorization: 'Bearer ' + token } : {}
	});
	try {
		const point = await api.post('/api/v1/service-points', { data: { name: uniq('Касса') } });
		await expect(point).toBeOK();
		const id = (await point.json()).id;
		const order = await createOrder(api, {
			service_point_id: id,
			prepayment: 10_000,
			payment_method: 'cash'
		});
		await page.goto('/reports?tab=receipts&period=all&p=' + id);
		const total = page
			.getByRole('table', { name: 'Поступления за период' })
			.getByRole('row', { name: /^Итого/ })
			.getByRole('cell')
			.last();
		await expect(total).toHaveText(money(10_000));
		const modifier = await mod(page);
		await page.keyboard.press(modifier + '+KeyF');
		const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
		await palette.getByRole('combobox').fill(String(order.id));
		await palette
			.getByRole('option', { name: new RegExp('№ ' + order.id + '(?!\\d)') })
			.first()
			.click();
		const panel = page.getByRole('dialog', { name: /^№/ });
		await panel.getByRole('button', { name: 'Внести предоплату…' }).click();
		const payment = page.getByRole('dialog', { name: 'Предоплата по заказу № ' + order.id });
		await payment.getByRole('textbox', { name: /^Сумма/ }).fill('250');
		await payment.getByRole('button', { name: /^Принять/ }).click();
		await expect(payment).toBeHidden();
		await page.keyboard.press('Escape');
		await expect(panel).toBeHidden();
		await expect(total).toHaveText(money(35_000));
	} finally {
		await api.dispose();
	}
});

test('debts group issued orders by client and refresh after the order closes', async ({
	page,
	playwright
}) => {
	await captureClipboard(page);
	await withOrders(page, playwright, async (api) => {
		const name = uniq('Клиент');
		const first = await createOrder(api, { clientName: name, prepayment: 10_000 });
		const second = await createOrder(api, { client: { existing: first.client_id } });
		for (const order of [first, second]) {
			const patched = await patchOrder(api, order.id, { final_price: 40_000, discount: 5_000 });
			await issue(api, order.id, patched.version, order.prepayment);
		}
		await page.goto('/reports');
		await page.getByRole('tab', { name: 'Долги' }).click();
		const table = page.getByRole('table', { name: 'Задолженность клиентов' });
		const row = table.getByRole('row', { name: new RegExp(name) });
		await expect(row.getByRole('cell')).toHaveText(money(60_000));
		await row.getByRole('button').click();
		await expect(page).toHaveURL(new RegExp(`tab=debts&client=${first.client_id}`));
		const details = page.getByRole('table', { name, exact: true });
		await expect(details.getByText(money(25_000))).toBeVisible();
		await expect(details.getByText(money(35_000))).toBeVisible();
		await details.getByText(money(25_000)).click({ button: 'right' });
		await expect(
			page.getByRole('menuitem', { name: 'Скопировать сообщение о долге' })
		).toBeVisible();
		await expect(page.getByRole('menuitem', { name: 'Принять оплату…' })).toBeVisible();
		await page.getByRole('menuitem', { name: 'Скопировать строку', exact: true }).click();
		await expect.poll(() => copied(page)).toContain('№ ' + first.id);
		expect(await copied(page)).toContain('250');
		await details.getByRole('button', { name: `№ ${first.id}`, exact: true }).click();
		const panel = page.getByRole('dialog', { name: /^№/ });
		await expect(panel).toBeVisible();
		await patchOrder(api, first.id, { final_price: 15_000 });
		await page.keyboard.press('Escape');
		await expect(panel).toBeHidden();
		await expect(row.getByRole('cell')).toHaveText(money(35_000));
		await expect(details.getByRole('button')).toHaveCount(1);
	});
});

test('после ошибки отчёт можно запросить повторно', async ({ page, playwright }) => {
	await withOrders(page, playwright, async (_api, brand) => {
		// Проверяем ручной повтор без автоматической загрузки по событию ready.
		await page.routeWebSocket('**/api/v1/orders/events*', () => {});
		await page.route(
			(url) => url.pathname === '/api/v1/reports/orders',
			(route) => route.abort(),
			{ times: 1 }
		);
		const address = '/reports?period=all&b=' + encodeURIComponent(brand);
		await page.goto(address);
		const error = page.getByRole('alert').filter({ hasText: 'Не удалось построить отчёт' });
		await error.getByRole('button', { name: 'Повторить' }).click();
		await expect(page.getByRole('group', { name: 'Итоги' })).toBeVisible();
		await expect(error).toBeHidden();
		await expect(page).toHaveURL(address);
	});
});
