import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import {
	expect,
	test as base,
	type APIRequestContext,
	type Page,
	type Locator
} from '@playwright/test';
import type { DiagnosticPage } from '$api/DiagnosticPage';
import type { Role } from '$api/Role';
import { adminOrigin } from './support/fresh';
import { createOrder, E2E_ADMIN_PASSWORD, fetchOrder, sessionToken, uniq } from './support/api';
import { orderPanel, signIn, signInAdmin } from './support/ui';
import { expectTidyLayout } from './support/layout';
import { downloadName } from './support/download';

const test = base.extend<{ api: APIRequestContext }>({
	baseURL: async ({ browserName }, use) => use(adminOrigin('diagnostics', browserName)),
	api: async ({ page, playwright, baseURL }, use) => {
		await signInAdmin(page);
		const api = await playwright.request.newContext({
			baseURL,
			extraHTTPHeaders: { Authorization: `Bearer ${await sessionToken(page)}` }
		});
		try {
			await use(api);
		} finally {
			await api.dispose();
		}
	}
});
test.use({ viewport: { width: 1366, height: 900 } });
const fixtures = resolve(process.cwd(), '../pc-diagnostics/tests/fixtures/v1');
const sample = (name: string) => resolve(fixtures, name + '.mwdiag');
const btn = (root: Page | Locator, name: string | RegExp) =>
	root.getByRole('button', { name, exact: typeof name === 'string' });
const pending = (page: Page) => btn(page, /^Входящие диагностики ·/);
const queue = (page: Page) =>
	page.getByRole('dialog', { name: 'Входящие диагностики', exact: true });
const card = (page: Page, id: number) => btn(page, 'Диагностика ПК · заказ № ' + id);
const history = (page: Page, id: number) =>
	page.getByRole('dialog', { name: 'Диагностика ПК · заказ № ' + id, exact: true });
const review = (page: Page) => page.getByRole('dialog', { name: 'Сверка отчёта', exact: true });
const accepted = (page: Page) => page.getByRole('dialog', { name: 'Диагностика ПК', exact: true });
const verify = (page: Page) =>
	page.getByRole('checkbox', { name: 'Сверил устройство и расхождения' });
const approve = (page: Page, id: number) => btn(page, 'Принять в заказ № ' + id);
const reportButton = (root: Locator, id: number) =>
	btn(root, new RegExp('^Открыть отчёт № ' + id + ' ·'));
const box = (root: Locator) => root.getByRole('textbox', { name: 'Номер заказа' });
const toasts = (page: Page) => page.getByRole('status', { name: 'Уведомления' });
const device = { device_type: 'Ноутбук', brand: 'Orion', model: 'N15', serial: 'DEMO-015' };
const make = (api: APIRequestContext) =>
	createOrder(api, { ...device, malfunction: uniq('Диагностика') });

async function list(api: APIRequestContext, id?: number) {
	const response = await api.get('/api/v1/diagnostics' + (id ? '?order_id=' + id : ''));
	await expect(response).toBeOK();
	return (await response.json()) as DiagnosticPage;
}

async function capture(page: Page, name: string, part?: Locator) {
	if (!process.env.MW_DIAGNOSTICS_PREVIEW) return;
	const path = test.info().outputPath(name + '.png');
	const options = { path, animations: 'disabled' as const };
	if (part) await part.screenshot(options);
	else await page.screenshot(options);
}

async function upload(page: Page, path: string) {
	const response = page.waitForResponse(
		(r) => r.request().method() === 'POST' && r.url().includes('/diagnostics/import')
	);
	await page.getByLabel('Выбрать файл .mwdiag', { exact: true }).setInputFiles(path);
	return await response;
}

async function receive(page: Page, name: string) {
	const read = page.waitForRequest(
		(r) => r.method() === 'GET' && /\/api\/v1\/diagnostics\/\d+$/.test(r.url())
	);
	const response = await upload(page, sample(name));
	expect(response.status()).toBe(200);
	const id = Number((await read).url().split('/').at(-1));
	await expect(accepted(page).or(review(page))).toBeVisible();
	return { id };
}
async function loadCard(page: Page, id: number) {
	await page.goto('/orders/' + id);
	await card(page, id).click();
	await expect(history(page, id)).toBeVisible();
}
async function sameFile(page: Page, name: string) {
	const saved = page.waitForEvent('download');
	await btn(page, 'Сохранить .mwdiag').click();
	const file = await saved;
	expect(downloadName(file)).toMatch(/\.mwdiag$/);
	expect((await readFile(await file.path())).equals(await readFile(sample(name)))).toBe(true);
}
async function tidy(page: Page, dialog: Locator, label: string) {
	await expectTidyLayout(
		page,
		[dialog.locator('.mw-dialog-head'), dialog.locator('.mw-dialog-foot')],
		{ label: ' · ' + label }
	);
	expect(
		await dialog.locator('.mw-dialog-body').evaluate((e) => e.scrollWidth - e.clientWidth)
	).toBeLessThanOrEqual(1);
}
async function chooseOrder(page: Page, id: number) {
	const form = review(page);
	await box(form).fill(String(id));
	await btn(form, 'Сверить').click();
	await expect(approve(page, id)).toBeVisible();
}

test('из карточки принимает оригинал один раз, сравнивает два прогона до решения и открывает на телефоне', async ({
	page,
	api
}) => {
	await expect(await api.put('/api/v1/orders/next-number', { data: { next: 1050 } })).toBeOK();
	const { id } = await make(api);
	expect(id).toBe(1050);
	await loadCard(page, id);
	const order = history(page, id);
	const own = order.getByRole('tab', { name: 'Этот заказ' });
	const workshop = order.getByRole('tab', { name: 'Входящие всей мастерской 0' });
	await expect(own).toHaveAttribute('aria-selected', 'true');
	await expect(order.getByRole('link', { name: 'Скачать ZIP' })).toHaveAttribute(
		'href',
		/MyWorkDiagnostics-0.2.0-win-x64-trial.zip$/
	);
	await expect(btn(order, 'Загрузить .mwdiag')).toBeVisible();
	await tidy(page, order, 'первый запуск');
	await capture(page, 'Start', order);
	await own.press('ArrowRight');
	await expect(workshop).toBeFocused();
	await expect(order.getByText('Сейчас нет отчётов на проверку')).toBeVisible();
	await capture(page, 'Workshop-empty', order);
	await page.setViewportSize({ width: 350, height: 710 });
	await expect(order).toHaveClass(/phone/);
	await tidy(page, order, 'пустая очередь на телефоне');
	await workshop.press('ArrowLeft');
	await expect(own).toBeFocused();
	await tidy(page, order, 'первый запуск на телефоне');
	await capture(page, 'Start-mobile', order);
	await btn(order, 'По сети').click();
	await expect(order).toContainText('Настройки → Сеть → Диагностика ПК');
	await tidy(page, order, 'сеть на телефоне');
	await page.setViewportSize({ width: 1366, height: 900 });
	await btn(order, 'По сети').click();
	const first = await receive(page, '01-before');
	await expect(approve(page, id)).toBeEnabled();
	await expect(review(page).getByRole('img', { name: /Температура/ })).toBeVisible();
	const note = 'Осмотр перед чисткой';
	await review(page).getByRole('textbox', { name: 'Пояснение к принятию' }).fill(note);
	await capture(page, 'Review', review(page));
	await approve(page, id).click();
	const approved = reportButton(history(page, id), first.id);
	await expect(approved).toHaveCount(1);
	await expect(approved).toContainText(note);
	const duplicate = await receive(page, '01-before');
	expect(duplicate.id).toBe(first.id);
	await expect(accepted(page).getByText(/уже принят в заказ № 1050/)).toBeVisible();
	await sameFile(page, '01-before');
	await btn(accepted(page), 'К списку').click();
	await expect(approved).toHaveCount(1);
	expect((await list(api, id)).total).toBe(1);
	const second = await receive(page, '02-after');
	const form = review(page);
	await form.getByRole('combobox', { name: 'Сравнить с отчётом' }).click();
	await page.getByRole('option', { name: /До ремонта/ }).click();
	await expect(page.getByText('−22 °C', { exact: true })).toBeVisible();
	await expect(page.getByText('−15 °C', { exact: true })).toBeVisible();
	const graph = form.getByRole('img', { name: /Температура/ });
	await expect(graph.locator('path')).toHaveCount(2);
	await expect(graph.locator('circle')).toHaveCount(2);
	const comparison = form.getByRole('region', { name: 'Сравнение отчётов' });
	await tidy(page, form, 'сравнение на компьютере');
	await comparison.scrollIntoViewIfNeeded();
	await capture(page, 'Comparison', form);
	await btn(form, 'Точные значения').click();
	const points = form.getByRole('region', { name: 'Точные значения' });
	await expect(points.getByText('1–30 из 901', { exact: true })).toHaveCount(2);
	await btn(points, 'Следующая страница').first().click();
	await expect(points.getByText('31–60 из 901', { exact: true })).toHaveCount(1);
	await btn(form, 'Точные значения').click();
	await btn(form, 'Изменения устройств и драйверов').click();
	await expect(form.getByRole('region', { name: 'Изменения устройств и драйверов' })).toContainText(
		/Bluetooth/
	);
	await btn(form, 'Изменения устройств и драйверов').click();
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(form).toHaveClass(/phone/);
	await tidy(page, form, 'сравнение на телефоне');
	await graph.scrollIntoViewIfNeeded();
	await capture(page, 'Comparison-mobile');
	expect((await list(api, id)).total).toBe(1);
	await approve(page, id).click();
	await expect(reportButton(history(page, id), second.id)).toBeVisible();
	await expect(approved).toHaveCount(1);
	await expect(history(page, id).getByText('Принятые отчёты')).toBeVisible();
	await tidy(page, history(page, id), 'две редакции');
	await capture(page, 'Order-mobile');
	expect((await list(api, id)).total).toBe(2);
	await page.setViewportSize({ width: 1366, height: 900 });
	await capture(page, 'Order', history(page, id));
});

async function employee(api: APIRequestContext, page: Page, role: Role) {
	const login = uniq('tech');
	const display = uniq('Мастер');
	const response = await api.post('/api/v1/users', {
		data: {
			login,
			display_name: display,
			password: E2E_ADMIN_PASSWORD,
			role_id: role.id,
			can_sign_in: true,
			is_master: false
		}
	});
	await expect(response).toBeOK();
	await signIn(page, login, E2E_ADMIN_PASSWORD);
	return display;
}

test('отчёт без номера приходит второму мастеру, не перехватывает ввод и открывается из уведомления', async ({
	page,
	api,
	browser,
	baseURL
}) => {
	const { id } = await make(api);
	const roles: Role[] = await (await api.get('/api/v1/roles')).json();
	const tech = roles.find(
		(r) => r.permissions.includes('orders_edit') && !r.permissions.includes('orders_delete')
	)!;
	const coworker = await browser.newPage({ baseURL });
	try {
		const actor = await employee(api, coworker, tech);
		await expect(btn(coworker, 'Входящие диагностики · 0')).toBeVisible();
		const field = coworker.getByRole('searchbox', { name: 'Фильтр списка' });
		await field.fill(uniq('Приёмка'));
		await pending(page).click();
		const row = await receive(page, '03-keyboard');
		await expect(review(page).getByText('Серийный номер не указан').first()).toBeVisible();
		await btn(review(page), 'К списку').click();
		await expect(reportButton(queue(page), row.id)).toContainText('Сверить');
		await capture(page, 'Workshop', queue(page));
		await loadCard(page, id);
		const historyDialog = history(page, id);
		await historyDialog.getByRole('tab', { name: 'Входящие всей мастерской 1' }).click();
		await reportButton(historyDialog, row.id).click();
		await expect(box(review(page))).toHaveValue('');
		await btn(review(page), 'К списку').click();
		await expect(
			historyDialog.getByRole('tab', { name: 'Входящие всей мастерской 1' })
		).toHaveAttribute('aria-selected', 'true');
		await historyDialog.getByRole('tab', { name: 'Этот заказ' }).click();
		await expect(reportButton(historyDialog, row.id)).toHaveCount(0);
		await historyDialog.getByRole('tab', { name: 'Входящие всей мастерской 1' }).click();
		await reportButton(historyDialog, row.id).click();
		await expect(box(review(page))).toHaveValue('');
		await expect(approve(page, id)).toHaveCount(0);
		await coworker.bringToFront();
		await coworker.evaluate(() => window.dispatchEvent(new Event('focus')));
		const invitation = toasts(coworker);
		await expect(invitation).toContainText('Получен отчёт диагностики ПК');
		await expect(field).toBeFocused();
		await expect(coworker.getByRole('dialog')).toHaveCount(0);
		await capture(coworker, 'Notice');
		await btn(invitation, 'Открыть отчёт').click();
		const form = review(coworker);
		await btn(form, 'Проверки и попытки').click();
		await expect(form.getByRole('region', { name: 'Проверки и попытки' })).toContainText(/Shift/);
		await expect(form.getByRole('img')).toHaveCount(0);
		await chooseOrder(coworker, id);
		await expect(approve(coworker, id)).toBeEnabled();
		await approve(coworker, id).click();
		await expect(queue(coworker).getByText('Сейчас нет отчётов на проверку')).toBeVisible();
		await page.bringToFront();
		await page.evaluate(() => window.dispatchEvent(new Event('focus')));
		await expect(accepted(page).getByText(/уже принят в заказ/)).toBeVisible();
		await expect(accepted(page)).toContainText(actor);
		await expect(btn(page, 'Отклонить')).toHaveCount(0);
		const rows = await list(api, id);
		expect(rows.items.map((e) => e.receipt.id)).toEqual([row.id]);
		expect(rows.items[0]?.receipt.decided_by).toBe(actor);
		await loadCard(coworker, id);
		await reportButton(history(coworker, id), row.id).click();
		await expect(accepted(coworker).getByText(/уже принят в заказ/)).toBeVisible();
		await expect(btn(accepted(coworker), 'Перенести в другой заказ')).toHaveCount(0);
	} finally {
		await coworker.close();
	}
});

test('конфликт устраняется осознанной сверкой, перенос требует другого заказа и причины, обе истории остаются доступны', async ({
	page,
	api
}) => {
	const old = await createOrder(api, { model: uniq('Другой ноутбук'), serial: 'DEMO-TEST' });
	const fresh = await make(api);
	await page.goto('/orders?q=' + encodeURIComponent(old.model) + '&chips=all');
	const grid = page.getByRole('grid', { name: 'Заказы' });
	await grid
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(old.id), exact: true }) })
		.getByRole('gridcell')
		.nth(3)
		.click();
	const panel = orderPanel(page, old.id);
	await card(page, old.id).click();
	const row = await receive(page, '06-protected');
	const form = review(page);
	await expect(form.getByText('Сработала защита', { exact: true })).toBeVisible();
	await expect(form.getByText(/Сработала защита · потеря датчика/)).toBeVisible();
	await expect(form.getByText(/Модель устройства отличается/)).toBeVisible();
	await expect(form.getByText(/Серийный номер не совпадает/)).toBeVisible();
	await expect(approve(page, old.id)).toBeDisabled();
	await verify(page).check();
	await box(form).fill(String(fresh.id));
	await expect(approve(page, old.id)).toHaveCount(0);
	await chooseOrder(page, old.id);
	await expect(verify(page)).not.toBeChecked();
	await expect(approve(page, old.id)).toBeDisabled();
	await capture(page, 'Mismatch', form);
	await verify(page).check();
	await approve(page, old.id).click();
	await reportButton(history(page, old.id), row.id).click();
	await btn(accepted(page), 'Перенести в другой заказ').click();
	const move = page.getByRole('dialog', { name: 'Перенос отчёта', exact: true });
	await expect(move).toContainText('DEMO-TEST');
	await move.getByRole('textbox', { name: /Причина переноса/ }).fill('Старая сверка');
	await box(move).fill(String(fresh.id));
	const before = await fetchOrder(api, old.id);
	await expect(
		await api.patch('/api/v1/orders/' + old.id + '?version=' + before.version, {
			data: { serial: 'UPDATED-563' }
		})
	).toBeOK();
	// После возвращения в окно MyWork перечитывает версию исходной карточки.
	await page.evaluate(() => window.dispatchEvent(new Event('focus')));
	await expect(move).toContainText('UPDATED-563');
	await expect(move).not.toContainText('DEMO-TEST');
	await expect(move.getByRole('textbox', { name: /Причина переноса/ })).toHaveValue('');
	await expect(move).toContainText('Исходный заказ изменился');
	await expect(btn(move, 'Перенести в заказ № ' + fresh.id)).toHaveCount(0);
	expect((await list(api, old.id)).total).toBe(1);
	expect((await list(api, fresh.id)).total).toBe(0);
	await box(move).fill(String(fresh.id));
	await btn(move, 'Сверить').click();
	const send = btn(move, 'Перенести в заказ № ' + fresh.id);
	await verify(page).check();
	await expect(send).toBeDisabled();
	const reason = 'Перепутаны заказы';
	await move.getByRole('textbox', { name: /Причина переноса/ }).fill(reason);
	await expect(send).toBeEnabled();
	await capture(page, 'Move', move);
	await send.click();
	await expect(history(page, old.id).getByText(/пока нет отчётов/)).toBeVisible();
	await btn(history(page, old.id), 'Закрыть').first().click();
	await expect(panel).toBeVisible();
	expect((await list(api, old.id)).total).toBe(0);
	expect((await list(api, fresh.id)).items.map((e) => e.receipt.id)).toEqual([row.id]);
	for (const id of [old.id, fresh.id]) {
		await page.goto('/orders/' + id);
		await expect(page.getByRole('group', { name: 'История изменений' })).toContainText(reason);
	}
	await card(page, fresh.id).click();
	await reportButton(history(page, fresh.id), row.id).click();
	await sameFile(page, '06-protected');
});

test('более ранняя редакция после полной требует сверки, обе сохраняются в заказе', async ({
	page,
	api
}) => {
	const { id } = await make(api);
	await loadCard(page, id);
	const later = await receive(page, '05-inspection');
	const form = review(page);
	await expect(approve(page, id)).toBeDisabled();
	await verify(page).check();
	await btn(form, 'Проверки и попытки').click();
	const attempts = form.getByRole('region', { name: 'Проверки и попытки' });
	await expect(attempts).toContainText('Последний подтверждённый результат');
	await expect(attempts).toContainText('Последняя попытка');
	await approve(page, id).click();
	await expect(reportButton(history(page, id), later.id)).toBeVisible();
	const earlier = await receive(page, '04-partial');
	await expect(
		form.getByText('У этого осмотра есть более новая редакция.', { exact: false })
	).toBeVisible();
	await expect(form.getByText(/Промежуточный снимок/)).toBeVisible();
	await expect(approve(page, id)).toBeDisabled();
	await verify(page).check();
	await approve(page, id).click();
	await expect(reportButton(history(page, id), earlier.id)).toContainText('Есть редакция 2');
	await expect(reportButton(history(page, id), later.id)).toBeVisible();
	const pageData = await list(api, id);
	expect(pageData.total).toBe(2);
	expect(pageData.items.map((r) => r.receipt.revision).sort()).toEqual([1, 2]);
	expect(new Set(pageData.items.map((r) => r.receipt.report_id)).size).toBe(1);
});

test('отклонение и отказ при повреждённом файле не меняют заказ, повторно отклонённое не попадает во входящие', async ({
	page,
	api
}) => {
	const order = await make(api);
	await loadCard(page, order.id);
	const modal = history(page, order.id);
	const old = (await list(api)).total;
	for (const [name, problem] of [
		['08-unknown', /поддержка формата версии/],
		['09-truncated', /повреждён|обрезан/i]
	] as const) {
		const res = await upload(page, sample(name));
		expect(res.status()).toBe(422);
		await expect(modal.getByRole('alert')).toContainText(problem);
	}
	await receive(page, '07-no-sensors');
	await expect(review(page).getByRole('img')).toHaveCount(0);
	await btn(review(page), 'Отклонить').click();
	await btn(page.getByRole('alertdialog'), 'Отмена').click();
	await expect(review(page)).toBeVisible();
	await btn(review(page), 'Отклонить').click();
	await btn(page.getByRole('alertdialog'), 'Отклонить отчёт').click();
	await expect(modal.getByText(/пока нет отчётов/)).toBeVisible();
	const duplicate = await upload(page, sample('07-no-sensors'));
	expect(duplicate.status()).toBe(200);
	await expect(modal.getByRole('alert')).toContainText(/уже отклонили/);
	expect((await list(api, order.id)).total).toBe(0);
	expect((await list(api)).total).toBe(old);
	expect((await fetchOrder(api, order.id)).version).toBe(order.version);
});

test('при отзыве права изменения заказов открытый отчёт закрывается и сервер запрещает импорт и скачивание', async ({
	api,
	browser,
	baseURL
}) => {
	const made = await api.post('/api/v1/roles', {
		data: { name: uniq('Осмотр'), permissions: ['orders_create', 'orders_edit'] }
	});
	await expect(made).toBeOK();
	const role: Role = await made.json();
	const coworker = await browser.newPage({ baseURL });
	try {
		await employee(api, coworker, role);
		await pending(coworker).click();
		const { id } = await receive(coworker, '01-before');
		await expect(btn(coworker, 'Сохранить .mwdiag')).toBeVisible();
		const count = (await list(api)).total;
		const headers = { Authorization: `Bearer ${await sessionToken(coworker)}` };
		await expect(
			await api.patch(`/api/v1/roles/${role.id}?version=${role.version}`, {
				data: { permissions: ['orders_create'] }
			})
		).toBeOK();
		await coworker.evaluate(() => window.dispatchEvent(new Event('focus')));
		await expect(accepted(coworker).or(review(coworker))).toHaveCount(0);
		await expect(pending(coworker)).toHaveCount(0);
		const root = '/api/v1/diagnostics';
		for (const path of [root, root + '/' + id, root + '/' + id + '/original']) {
			expect((await coworker.request.get(path, { headers })).status()).toBe(403);
		}
		expect(
			(
				await coworker.request.post(root + '/import', {
					headers,
					data: await readFile(sample('02-after'))
				})
			).status()
		).toBe(403);
		expect((await list(api)).total).toBe(count);
	} finally {
		await coworker.close();
	}
});

test.describe('на телефоне с крупным шрифтом', () => {
	test.use({ viewport: { width: 320, height: 680 }, hasTouch: true, isMobile: true });
	test('входящие, поиск и остальные кнопки шапки доступны касанием без прокрутки', async ({
		page
	}) => {
		await page.addInitScript(() =>
			localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
		);
		await signInAdmin(page);
		const bar = page.getByRole('banner');
		const incoming = pending(page);
		await expect(incoming).toBeVisible();
		await expectTidyLayout(page, [bar], { label: ' · входящие, 320 пикселей при 150%' });
		const search = btn(bar, 'Найти или выполнить');
		const boxes = await bar.getByRole('button').evaluateAll((nodes) =>
			nodes.map((node) => {
				const r = node.getBoundingClientRect();
				return [r.left, r.right, r.width] as const;
			})
		);
		let right = 0;
		for (const [x, end, width] of boxes) {
			expect(x).toBeGreaterThanOrEqual(right);
			expect(end).toBeLessThanOrEqual(320);
			expect(width).toBeGreaterThanOrEqual(44);
			right = end;
		}
		await expect(search).toBeVisible();
		await incoming.tap();
		await expect(queue(page)).toBeVisible();
		await tidy(page, queue(page), 'входящие, 320 пикселей при 150%');
		await capture(page, 'Inbox-small');
	});
});
