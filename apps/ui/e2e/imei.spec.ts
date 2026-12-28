import { expect, type Page } from '@playwright/test';
import { test } from './support/intake';
import { createOrder, fetchOrder, patchOrder, uniq, uniqPhone } from './support/api';
import { mod } from './support/ui';

async function intake(page: Page) {
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const sheet = page.getByRole('dialog', { name: 'Новый заказ' });
	await expect(sheet).toBeVisible();
	return {
		sheet,
		serial: sheet.getByRole('textbox', { name: 'IMEI или серийный номер' }),
		brand: sheet.getByRole('combobox', { name: /^Бренд/ }),
		model: sheet.getByRole('combobox', { name: /^Модель/ }),
		card: page.getByRole('dialog', { name: 'Сведения по IMEI' })
	};
}

test('Предложение по TAC не забирает фокус, заполняет только с согласия и сохраняет исходный IMEI', async ({
	page,
	request
}) => {
	const queries: unknown[] = [];
	page.on('request', (r) => {
		if (r.url().endsWith('/devices/tac-lookup')) queries.push(r.postDataJSON());
	});
	const { sheet, serial, brand, model, card } = await intake(page);
	await sheet.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	await sheet.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Проверка'));
	await sheet.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
	const password = sheet.getByLabel('Пароль', { exact: true });
	const gap = async () => (await password.boundingBox())!.y - (await serial.boundingBox())!.y;
	await serial.focus();
	const before = await gap();
	await serial.fill('3500 4084');
	await expect(card.getByRole('button', { name: 'Заполнить', exact: true })).toBeVisible();
	await expect(serial).toBeFocused();
	expect(await gap()).toBeCloseTo(before);
	await expect(card).toContainText('Samsung Galaxy A56 5G');
	await expect(card).toContainText('Optus');
	await expect(card).toContainText('MoazEb');
	await serial.pressSequentially('-0000006');
	await card.getByRole('button', { name: 'Не сейчас' }).click();
	await expect(card).toBeHidden();
	await expect(brand).toHaveValue('');
	await expect(model).toHaveValue('');
	await sheet.getByRole('button', { name: 'Заполнить по IMEI' }).click();
	await card.getByRole('button', { name: 'Заполнить', exact: true }).click();
	await expect(brand).toHaveValue('Samsung');
	await expect(model).toHaveValue('Galaxy A56 5G');
	await expect(sheet.getByRole('button', { name: 'Данные совпадают с IMEI' })).toBeVisible();
	await expect(card).toBeHidden();
	await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Не заряжается');
	await sheet.getByRole('button', { name: /^Принять(?:\s*(?:Ctrl|⌘)|$)/ }).click();
	await expect(sheet).toBeHidden();
	const toast = page.getByRole('status', { name: 'Уведомления' }).getByText(/^Принят № \d+$/);
	await expect(toast).toBeVisible();
	const order = await fetchOrder(request, Number((await toast.innerText()).replace(/\D/g, '')));
	expect(order).toMatchObject({
		serial: '3500 4084-0000006',
		brand: 'Samsung',
		model: 'Galaxy A56 5G',
		device_type: 'Телефон'
	});
	expect(queries).toEqual([{ tac: '35004084' }]);
});

test('цифровой S/N сохраняет нули в черновике, заказе и истории, смена типа не меняет номер', async ({
	page,
	request
}) => {
	const queries: string[] = [];
	page.on('request', (r) => {
		if (r.url().endsWith('/devices/tac-lookup')) queries.push(r.url());
	});
	const { sheet, serial, card } = await intake(page);
	const sn = sheet.getByRole('button', { name: 'S/N', exact: true });
	await sn.focus();
	await sn.press('Space');
	await expect(sn).toHaveAttribute('aria-pressed', 'true');
	const value = '011245000000007';
	await serial.fill(value);
	await sheet.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Приём'));
	await sheet.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
	await sheet.getByRole('combobox', { name: /^Бренд/ }).fill('Телефон');
	await sheet.getByRole('combobox', { name: /^Модель/ }).fill(uniq('Модель'));
	await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Пропадает звук');
	await sheet.getByRole('button', { name: 'Закрыть', exact: true }).click();
	await expect(sheet).toBeHidden();
	await page.keyboard.press('n');
	await expect(sn).toHaveAttribute('aria-pressed', 'true');
	await expect(serial).toHaveValue(value);
	await expect(card).toBeHidden();
	const made = page.waitForResponse(
		(r) => r.url().endsWith('/api/v1/orders') && r.request().method() === 'POST'
	);
	await sheet.getByRole('button', { name: /^Принять(?:\s*(?:Ctrl|⌘)|$)/ }).click();
	const { id } = await (await made).json();
	await expect(sheet).toBeHidden();
	expect(queries).toHaveLength(0);
	expect(await fetchOrder(request, id)).toMatchObject({ serial: value, serial_kind: 'sn' });
	await page.goto(`/orders/${id}`);
	const main = page.getByRole('main');
	await main.getByRole('button', { name: 'История устройства' }).click();
	await expect(page.getByRole('dialog', { name: 'История устройства' })).toContainText(
		'S/N ' + value
	);
	await page.keyboard.press('Escape');
	const imei = main.getByRole('button', { name: 'IMEI', exact: true });
	await imei.click();
	await expect.poll(async () => (await fetchOrder(request, id)).serial_kind).toBe('imei');
	await imei.click();
	await expect.poll(async () => (await fetchOrder(request, id)).serial_kind).toBeNull();
	expect((await fetchOrder(request, id)).serial).toBe(value);
});

test('при конфликте один выбор сохраняет номер и тип вместе', async ({ page, request }) => {
	const original = await createOrder(request, { serial: uniq('SN'), serial_kind: 'sn' });
	await page.goto(`/orders/${original.id}`);
	const main = page.getByRole('main');
	const serial = main.getByRole('textbox', { name: 'IMEI/серийный' });
	const sn = main.getByRole('button', { name: 'S/N', exact: true });
	await expect(serial).toHaveValue(original.serial);
	await serial.focus();
	const other = await patchOrder(request, original.id, { serial: uniq('SN'), color: 'Синий' });
	await serial.clear();
	await serial.press('Tab');
	const choice = main.getByRole('group', { name: /IMEI\/серийный.+изменили/ });
	await expect(choice).toContainText(`S/N · ${other.serial}`);
	await expect(main.getByRole('button', { name: 'Взять новое' })).toHaveCount(1);
	await choice.getByRole('button', { name: 'Взять новое' }).click();
	await expect(serial).toHaveValue(other.serial);
	await expect(sn).toHaveAttribute('aria-pressed', 'true');
	expect(await fetchOrder(request, original.id)).toMatchObject({
		version: other.version,
		serial: other.serial,
		serial_kind: 'sn'
	});

	await serial.focus();
	await patchOrder(request, original.id, { serial_kind: 'imei' });
	const mine = uniq('SN');
	await serial.fill(mine);
	await serial.press('Tab');
	await expect(choice).toContainText(`IMEI · ${other.serial}`);
	await expect(main.getByRole('button', { name: 'Оставить моё' })).toHaveCount(1);
	await choice.getByRole('button', { name: 'Оставить моё' }).click();
	await expect(choice).toBeHidden();
	await expect
		.poll(() => fetchOrder(request, original.id))
		.toMatchObject({
			color: 'Синий',
			serial: mine,
			serial_kind: 'sn'
		});
});

test('Можно продолжать ввод, закрыть подсказку клавишей Escape и перейти в другое поле', async ({
	page
}) => {
	const { sheet, serial, card, brand } = await intake(page);
	await serial.fill('35004084');
	await expect(card).toBeVisible();
	await serial.press('Escape');
	await expect(card).toBeHidden();
	await expect(serial).toBeFocused();
	await sheet.getByRole('button', { name: 'Заполнить по IMEI' }).click();
	await expect(card).toBeVisible();
	await brand.click();
	await expect(brand).toBeFocused();
	await expect(card).toBeHidden();
	await expect(brand).toHaveValue('');
});

test('После выбора аппарата из прошлых заказов доступны только сведения по IMEI', async ({
	page,
	request,
	browserName
}) => {
	const past = await createOrder(request, {
		serial: browserName === 'webkit' ? '35016850220000' : '35016850110000',
		brand: 'Apple',
		model: uniq('Ручная модель')
	});
	const { sheet, serial, brand, model, card } = await intake(page);
	await serial.fill(past.serial);
	await expect(card).toBeVisible();
	await serial.press('Escape');
	const seen = sheet.getByRole('list', { name: 'Этот IMEI уже был' });
	await seen.getByRole('button', { name: new RegExp(`№ ${past.id}(?!\\d)`) }).click();
	const history = page.getByRole('dialog', { name: 'История устройства' });
	await history.getByRole('button', { name: 'Выбрать это устройство' }).click();
	await expect(model).toHaveValue(past.model);
	await sheet.getByRole('button', { name: 'Данные не совпадают с IMEI' }).click();
	await expect(card).toContainText('Устройство уже выбрано из истории');
	await expect(card).toContainText('Apple iPhone 15');
	await expect(card.getByRole('button', { name: /Заменить|Заполнить/ })).toHaveCount(0);
	await expect(brand).toHaveValue('Apple');
	await expect(model).toHaveValue(past.model);
	await expect(serial).toHaveValue(past.serial);
});

test('При переходе клавишей Tab подсказка не заслоняет следующее поле', async ({ page }) => {
	const { sheet, serial, card } = await intake(page);
	await serial.fill('35004084');
	await expect(card).toBeVisible();
	await serial.press('Tab');
	const mark = sheet.getByRole('button', { name: 'Заполнить по IMEI' });
	// WebKit на Mac может пропускать кнопки при переходе по Tab.
	if (await mark.evaluate((node) => node.matches(':focus'))) await page.keyboard.press('Tab');
	await expect(sheet.getByLabel('Пароль', { exact: true })).toBeFocused();
	await expect(card).toBeHidden();
	await mark.focus();
	await page.keyboard.down('Enter');
	await expect(card.getByRole('button', { name: 'Заполнить', exact: true })).toBeFocused();
	await page.keyboard.down('Enter');
	await page.keyboard.up('Enter');
	await expect(card.getByRole('button', { name: 'Заполнить', exact: true })).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(card).toBeHidden();
	await expect(serial).toBeFocused();
});

test('Подтверждение замены сохраняет фокус и требует отдельного нажатия Enter', async ({
	page
}) => {
	const { sheet, serial, brand, model, card } = await intake(page);
	await brand.fill('Apple');
	await model.fill('iPhone 15');
	await serial.fill('350040840000006');
	await sheet.getByRole('button', { name: 'Данные не совпадают с IMEI' }).focus();
	await page.keyboard.press('Enter');
	await expect(card.getByRole('button', { name: 'Заменить по IMEI' })).toBeFocused();
	await page.keyboard.down('Enter');
	const confirm = card.getByRole('button', { name: 'Подтвердить замену' });
	await expect(confirm).toBeFocused();
	await page.keyboard.down('Enter');
	await page.keyboard.up('Enter');
	await expect(confirm).toBeFocused();
	await expect(brand).toHaveValue('Apple');
	await expect(model).toHaveValue('iPhone 15');
	await page.keyboard.press('Enter');
	await expect(card).toBeHidden();
	await expect(serial).toBeFocused();
	await expect(brand).toHaveValue('Samsung');
	await expect(model).toHaveValue('Galaxy A56 5G');
});

test('Ctrl или ⌘ с Enter в подтверждении меняет только модель и не отдаёт заказ на приём', async ({
	page
}) => {
	const { sheet, serial, brand, model, card } = await intake(page);
	await sheet.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	await sheet.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Ввод с клавиатуры'));
	await sheet.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
	await sheet.getByRole('textbox', { name: /^Неисправность/ }).fill('Не заряжается');
	await brand.fill('Apple');
	await model.fill('iPhone 15');
	await serial.fill('350040840000006');
	await sheet.getByRole('button', { name: 'Данные не совпадают с IMEI' }).click();
	await card.getByRole('button', { name: 'Заменить по IMEI' }).click();
	const confirm = card.getByRole('button', { name: 'Подтвердить замену' });
	const modifier = await mod(page);
	const accept = modifier + '+Enter';
	let submissions = 0;
	page.on('request', (r) => {
		if (r.method() === 'POST' && r.url().endsWith('/api/v1/orders')) submissions++;
	});
	await confirm.focus();
	await page.keyboard.down(modifier);
	await page.keyboard.down('Enter');
	await expect(card).toBeHidden();
	await expect(serial).toBeFocused();
	await page.keyboard.down('Enter');
	await page.keyboard.up('Enter');
	await page.keyboard.up(modifier);
	await expect(model).toHaveValue('Galaxy A56 5G');
	await expect(sheet).toBeVisible();
	expect(submissions).toBe(0);
	await serial.press(accept);
	await expect(sheet).toBeHidden();
	expect(submissions).toBe(1);
});

test('Неполную подпись справочника можно посмотреть без подстановки в поля', async ({ page }) => {
	const { sheet, serial, brand, model, card } = await intake(page);
	await serial.fill('01124500');
	await sheet.getByRole('button', { name: 'Сверить данные по IMEI' }).click();
	await expect(card).toContainText('В справочнике нет точной пары');
	await expect(card).toContainText('Optus');
	await expect(card.getByRole('button', { name: /Заменить|Заполнить/ })).toHaveCount(0);
	await expect(brand).toHaveValue('');
	await expect(model).toHaveValue('');
});

test('Сверка на узком экране показывает различия, сохраняет ручной ввод и не выбирает спорную модель', async ({
	page
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	const { sheet, serial, brand, model, card } = await intake(page);
	await brand.fill('Apple');
	await model.fill('iPhone 15');
	await serial.fill('350168500000006');
	const ok = sheet.getByRole('button', { name: 'Данные совпадают с IMEI' });
	await expect(ok).toBeVisible();
	await ok.focus();
	await page.keyboard.press('Enter');
	await expect(card).toContainText('Apple iPhone 15');
	await expect(card).toContainText('35016850');
	await card.getByRole('button', { name: 'Закрыть' }).click();
	await serial.fill('350040840000006');
	const warning = sheet.getByRole('button', { name: 'Данные не совпадают с IMEI' });
	await expect(warning).toBeVisible();
	await warning.click();
	await expect(card).toContainText('Apple iPhone 15');
	await expect(card).toContainText('Samsung Galaxy A56 5G');
	await expect(card).toContainText('Samsung Electronics');
	await expect.poll(() => card.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
	await card.getByRole('button', { name: 'Заменить по IMEI' }).click();
	await card.getByRole('button', { name: 'Отмена' }).click();
	await expect(model).toHaveValue('iPhone 15');
	await serial.fill('86967805');
	await sheet.getByRole('button', { name: 'Несколько вариантов по IMEI' }).click();
	await expect(card).toContainText('vivo');
	await expect(card).toContainText('realme');
	await expect(card.getByRole('button', { name: /Заполнить|Заменить/ })).toHaveCount(0);
	await serial.fill('SN-35004084');
	await expect(card).toBeHidden();
	await expect(warning).toHaveCount(0);
	await expect(brand).toHaveValue('Apple');
	await expect(model).toHaveValue('iPhone 15');
});
