import { expect, type Page } from '@playwright/test';
import { test } from './support/intake';
import type { Order } from '$api/Order';
import { createOrder, fetchOrder, patchOrder, uniq, issueOnCredit } from './support/api';
import { mod } from './support/ui';

const history = (p: Page) => p.getByRole('dialog', { name: 'История устройства' });
const intake = (p: Page) => p.getByRole('dialog', { name: 'Новый заказ' });
const openHistory = (p: Page) =>
	p.getByRole('main').getByRole('button', { name: 'История устройства' }).click();

test('все устройства одного клиента · поиск за первой страницей, история и повтор в приёмке', async ({
	page,
	request
}) => {
	const clientName = uniq('Заказчик');
	const serial = uniq('00180');
	const first = await createOrder(request, {
		clientName,
		serial,
		serial_kind: 'sn',
		model: uniq('Старшая'),
		malfunction: uniq('Сбой')
	});
	const stranger = await createOrder(request, { serial, model: uniq('Чужой') });
	for (let i = 0; i < 20; i++) {
		await createOrder(request, { client: { existing: first.client_id }, model: uniq('Свежий') });
	}
	await page.goto(`/clients?client=${first.client_id}`);
	const panel = page.getByRole('dialog', { name: clientName });
	const inline = panel.getByRole('region', { name: 'Устройства клиента' });
	const embeddedSearch = inline.getByRole('searchbox', { name: 'Поиск по устройствам' });
	await expect(embeddedSearch).toBeVisible();
	const rows = inline.getByRole('list', { name: 'Устройства клиента' }).getByRole('listitem');
	await expect(rows).toHaveCount(20);
	// Рядом со счётчиком должен быть виден и последний вариант поиска — номер заказа.
	const hint = await embeddedSearch.evaluate(async (input: HTMLInputElement) => {
		await document.fonts.ready;
		const style = getComputedStyle(input);
		const ctx = document.createElement('canvas').getContext('2d')!;
		ctx.font = [style.fontWeight, style.fontSize, style.fontFamily].join(' ');
		return { width: input.clientWidth, text: ctx.measureText(input.placeholder).width };
	});
	expect(hint.width).toBeGreaterThanOrEqual(hint.text);
	const selected = rows.nth(1).getByRole('button');
	await selected.click();
	await rows.last().scrollIntoViewIfNeeded();
	await expect(rows).toHaveCount(21);
	await expect(selected).toHaveAttribute('aria-pressed', 'true');
	await expect(rows.last()).toContainText(first.model);
	await embeddedSearch.fill(serial);
	await expect(rows).toHaveCount(1);
	await expect(inline).toContainText(first.malfunction);
	await expect(inline).not.toContainText(stranger.model);
	await inline.getByRole('button', { name: `№ ${first.id}`, exact: true }).click();
	await page.getByRole('link', { name: '← к клиенту' }).click();
	await expect(embeddedSearch).toBeVisible();
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(embeddedSearch).toHaveCount(0);
	const all = panel.getByRole('button', { name: /Все устройства/ });
	await expect(all).toContainText('21');
	await all.click();
	const dialog = page.getByRole('dialog', { name: 'Все устройства', exact: true });
	const list = dialog.getByRole('list', { name: 'Устройства клиента' });
	await expect(list.getByRole('listitem')).toHaveCount(20);
	await expect(list).not.toContainText(first.model);
	const search = dialog.getByRole('searchbox', { name: 'Поиск по устройствам' });
	await expect(search).toBeFocused();
	await search.fill(serial);
	await expect(list.getByRole('listitem')).toHaveCount(1);
	await expect(list).toContainText(first.model);
	await expect(dialog).not.toContainText(stranger.model);
	await expect(dialog.getByRole('button', { name: `№ ${first.id}`, exact: true })).toBeVisible();
	await expect(dialog).toContainText(first.malfunction);
	await search.fill(uniq('Нет такого'));
	await expect(dialog).toContainText('Устройства не найдены');
	await expect(dialog.getByRole('button', { name: 'Принять повторно' })).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(all).toBeFocused();
	await panel.getByRole('button', { name: 'Новый заказ' }).click();
	const sheet = intake(page);
	await sheet.getByRole('button', { name: /Все устройства/ }).click();
	await search.fill(`№ ${first.id}`);
	await expect(dialog).toContainText(first.malfunction);
	for (const section of [dialog, list, dialog.getByRole('region', { name: 'История ремонтов' })]) {
		await expect.poll(() => section.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	}
	await dialog.getByRole('button', { name: 'Принять повторно' }).click();
	await expect(dialog).toBeHidden();
	await expect(sheet.getByRole('textbox', { name: 'IMEI или серийный номер' })).toHaveValue(serial);
	await expect(sheet.getByRole('button', { name: 'S/N', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect(sheet.getByRole('checkbox', { name: /Создать ещё один заказ/ })).toBeVisible();
});

test('один номер · видны только совпадения клиента, карточки объединяются после сверки', async ({
	page,
	request
}) => {
	const serial = uniq('DEMO');
	const prior = await createOrder(request, { serial, malfunction: uniq('Старый дефект') });
	const other = await createOrder(request, { serial, malfunction: uniq('Чужой дефект') });
	const current = await createOrder(request, { serial, client: { existing: prior.client_id } });
	await page.goto(`/orders/${current.id}`);
	await openHistory(page);
	const dialog = history(page);
	const matches = dialog.getByRole('region', { name: /Совпадения по номеру/ });
	await expect(matches).toContainText(prior.malfunction);
	await expect(dialog).not.toContainText(other.malfunction);
	await expect(dialog).toContainText('Заказов в карточке — 1');
	await matches.getByRole('button', { name: /Сверить/ }).click();
	await dialog.getByRole('button', { name: 'Объединить карточки' }).click();
	await expect(dialog.getByRole('button', { name: 'Подтвердить объединение' })).toBeVisible();
	expect((await fetchOrder(request, current.id)).device!.device_id).toBe(current.device!.device_id);
	await dialog.getByRole('button', { name: 'Подтвердить объединение' }).click();
	await expect(dialog).toContainText('Обращений за всё время — 2');
	await expect(matches).toHaveCount(0);
	expect((await fetchOrder(request, current.id)).device!.device_id).toBe(prior.device!.device_id);
	expect((await fetchOrder(request, other.id)).device!.device_id).toBe(other.device!.device_id);
});

test('аппарат без IMEI · подтверждение второго заказа, новый дефект и отдельный черновик', async ({
	page,
	request
}) => {
	const first = await createOrder(request, {
		model: uniq('Без номера'),
		serial: '',
		color: 'Синий',
		device_password: '1111',
		internal_comment: uniq('Не переносить'),
		prepayment: 50000
	});
	await page.goto(`/orders/${first.id}`);
	await openHistory(page);
	const dialog = history(page);
	await expect(dialog).toContainText(first.model);
	await dialog.getByRole('button', { name: 'Принять повторно' }).click();
	const sheet = intake(page);
	await expect(sheet.getByRole('combobox', { name: /^Модель/ })).toHaveValue(first.model);
	await expect(sheet.getByRole('textbox', { name: /^Неисправность/ })).toHaveValue('');
	await expect(sheet.getByRole('textbox', { name: 'Предоплата' })).toHaveValue('');
	await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Пропадает звук');
	const next = sheet.getByRole('button', { name: /^Ещё устройство/ });
	await next.click();
	await expect(sheet).toContainText('Подтвердите новый приём');
	await sheet.getByRole('checkbox', { name: /Создать ещё один заказ/ }).check();
	const made = page.waitForResponse(
		(r) => r.url().endsWith('/api/v1/orders') && r.request().method() === 'POST'
	);
	await next.click();
	const second = (await (await made).json()) as Order;
	expect(second.id).not.toBe(first.id);
	expect(second).toMatchObject({
		client_id: first.client_id,
		malfunction: 'Пропадает звук',
		device_password: '',
		internal_comment: '',
		color: 'Синий',
		paid: 0,
		device: { device_id: first.device!.device_id, related_order_id: null }
	});
	await expect(sheet.getByRole('combobox', { name: /^Модель/ })).toHaveValue('');
	await expect(sheet.getByRole('button', { name: 'Снять привязку' })).toHaveCount(0);
	await page.goto(`/clients?client=${first.client_id}`);
	const devices = page.getByRole('list', { name: 'Устройства клиента' });
	await expect(devices.getByRole('listitem')).toHaveCount(1);
	await devices.getByRole('button', { name: new RegExp(first.model) }).click();
	const repairs = page.getByRole('region', { name: 'История ремонтов' });
	await expect(repairs).toContainText(first.malfunction);
	await expect(repairs).toContainText(second.malfunction);
	await expect(repairs).not.toContainText(first.internal_comment);
});

test('прежний номер, заметка об аппарате, объединение дубликатов и отделение одного заказа', async ({
	page,
	request
}) => {
	const serial = uniq('OLD');
	const first = await createOrder(request, { model: uniq('Корпус'), serial });
	const second = await createOrder(request, {
		client: { existing: first.client_id },
		model: uniq('Второй'),
		serial: uniq('NEW')
	});
	await patchOrder(request, first.id, { serial: uniq('Плата') });
	await page.goto(`/orders/${first.id}`);
	await openHistory(page);
	const dialog = history(page);
	await dialog.getByRole('button', { name: 'Изменить заметку' }).click();
	await dialog.getByRole('textbox', { name: 'Заметка об устройстве' }).fill('Плата заменена');
	await dialog.getByRole('button', { name: 'Сохранить заметку' }).click();
	await expect(dialog.getByText('Плата заменена')).toBeVisible();
	await dialog.getByRole('button', { name: 'Исправить привязку' }).click();
	await dialog.getByRole('textbox', { name: 'Найти другое устройство' }).fill(second.serial);
	await dialog.getByRole('button', { name: new RegExp(second.model) }).click();
	await dialog.getByRole('button', { name: 'Объединить карточки' }).click();
	await expect(dialog).toContainText(`№ ${second.id}`);
	await dialog.getByRole('button', { name: 'Подтвердить объединение' }).click();
	await expect
		.poll(async () => (await fetchOrder(request, first.id)).device!.device_id)
		.toBe(second.device!.device_id);
	await expect(dialog.getByRole('button', { name: 'Исправить привязку' })).toBeEnabled();
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press((await mod(page)) + '+f');
	await page
		.getByRole('dialog', { name: 'Найти или выполнить' })
		.getByRole('combobox')
		.fill(serial);
	await page.getByRole('option').filter({ hasText: second.model }).first().click();
	await expect(dialog).toContainText('Плата заменена');
	await expect(dialog).toContainText(serial);
	await page.keyboard.press('Escape');
	await page.goto(`/orders/${first.id}`);
	await openHistory(page);
	await dialog.getByRole('button', { name: 'Исправить привязку' }).click();
	await dialog.getByRole('button', { name: 'Отделить заказ' }).click();
	await dialog.getByRole('button', { name: 'Подтвердить отделение' }).click();
	await expect
		.poll(async () => (await fetchOrder(request, first.id)).device!.device_id)
		.not.toBe(second.device!.device_id);
});

for (const warranty of [false, true]) {
	test(`повторный приём · ${warranty ? 'проверка гарантии' : 'повтор дефекта'} по первому из двух ремонтов`, async ({
		page,
		request
	}) => {
		const display = await createOrder(request, {
			model: uniq('Выбор'),
			master: 'Тестов',
			warranty: '30 дней',
			device_password: '1111'
		});
		const first = await issueOnCredit(
			request,
			await patchOrder(request, display.id, { work_done: 'Дисплей', final_price: 500000 })
		);
		const { device_id, device_version } = first.device!;
		const later = await createOrder(request, {
			model: display.model,
			client: { existing: first.client_id },
			master: 'Тестов',
			device: {
				device_id,
				device_version,
				warranty: false,
				confirm_open: false,
				related_order_id: null
			}
		});
		const second = await issueOnCredit(
			request,
			await patchOrder(request, later.id, { work_done: 'Батарея', final_price: 200000 })
		);
		await page.goto(`/orders/${second.id}`);
		await openHistory(page);
		await history(page).getByRole('button', { name: 'Принять повторно' }).click();
		const sheet = intake(page);
		await sheet.getByRole('combobox', { name: 'Причина обращения' }).click();
		await page
			.getByRole('option', { name: warranty ? 'Проверка гарантии' : 'Повтор неисправности' })
			.click();
		const source = sheet.getByRole('combobox', { name: 'Исходный заказ' });
		await expect(source).toContainText('Выберите ремонт');
		await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Погас экран');
		await sheet.getByRole('button', { name: /^Принять/ }).click();
		await expect(sheet).toContainText('Выберите исходный заказ');
		if (warranty) {
			await sheet.getByRole('button', { name: 'Варианты приёма' }).click();
			await expect(page.getByRole('menuitem', { name: 'Акт приёма по гарантии' })).toBeVisible();
			await expect(page.getByRole('menuitem', { name: /^1 акт/ })).toHaveCount(0);
			await page.keyboard.press('Escape');
		}
		await source.click();
		await page.getByRole('option', { name: /Дисплей/ }).click();
		await expect(sheet.getByRole('region', { name: 'Выбранное устройство' })).toContainText(
			'Гарантия до'
		);
		await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Погас экран');
		const received = page.waitForResponse(
			(r) => r.url().endsWith('/api/v1/orders') && r.request().method() === 'POST'
		);
		await sheet.getByRole('button', { name: /^Принять/ }).click();
		const response = await received;
		expect(response.ok(), await response.text()).toBe(true);
		const child = (await response.json()) as Order;
		expect(child).toMatchObject({
			malfunction: 'Погас экран',
			device_password: '',
			paid: 0,
			device: { device_id, related_order_id: first.id, warranty_state: warranty ? 'pending' : null }
		});
		await page.goto(`/orders/${child.id}`);
		const card = page.getByRole('main');
		await expect(card).toContainText(warranty ? 'Проверка гарантии' : 'Повтор неисправности');
		await openHistory(page);
		await expect(history(page)).toContainText('Дисплей');
		await expect(history(page)).toContainText('Батарея');
		await expect(history(page)).toContainText('Погас экран');
	});
}
