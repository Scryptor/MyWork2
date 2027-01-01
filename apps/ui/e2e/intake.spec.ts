import { expect, type APIRequestContext, type Page, type Route } from '@playwright/test';
import { test } from './support/intake';
import type { DictionaryItem } from '$api/DictionaryItem';
import type { OrderPage } from '$api/OrderPage';
import {
	addDictionaryItem,
	createClient,
	createOrder,
	deleteOrder,
	fetchClient,
	fetchOrder,
	masterId,
	issueOnCredit,
	patchOrder,
	tinyPng,
	uniq,
	uniqPhone
} from './support/api';
import { mod, orderPanel as panelOf } from './support/ui';

// The server on 4173 runs without sign-in: every right, so a value added in a field («Добавить «…»», or
// Enter) also fills its dictionary. Its settings keep «intake_required_fields» on: the brand and the
// model are required too.

const sheetOf = (page: Page) => page.getByRole('dialog', { name: 'Новый заказ' });
const phoneOf = (page: Page) =>
	sheetOf(page).getByRole('combobox', { name: 'Телефон', exact: true });
const nameOf = (page: Page) => sheetOf(page).getByRole('combobox', { name: 'ФИО', exact: true });
const typeOf = (page: Page) => sheetOf(page).getByRole('combobox', { name: /^Тип устройства/ });
const malfunctionOf = (page: Page) =>
	sheetOf(page).getByRole('textbox', { name: /^Неисправность/ });
const prepaymentOf = (page: Page) => sheetOf(page).getByRole('textbox', { name: 'Предоплата' });
const completenessOf = (page: Page) =>
	sheetOf(page).getByRole('combobox', { name: 'Комплектность' });
const conditionOf = (page: Page) =>
	sheetOf(page).getByRole('combobox', { name: 'Внешнее состояние' });
/** The × of a value chosen in «Комплектность» or «Внешнее состояние». */
const tagOf = (page: Page, value: string) =>
	sheetOf(page).getByRole('button', { name: `Убрать: ${value}`, exact: true });
const summaryOf = (page: Page) => sheetOf(page).getByRole('complementary', { name: 'Сводка' });
const acceptOrderOf = (page: Page) =>
	sheetOf(page).getByRole('button', { name: /^Принять(?:\s*(?:Ctrl|⌘)|$)/ });
const toastsOf = (page: Page) => page.getByRole('status', { name: 'Уведомления' });
const photoZoneOf = (page: Page) => sheetOf(page).getByRole('group', { name: 'Область для фото' });
const photoTilesOf = (page: Page) =>
	sheetOf(page)
		.getByRole('group', { name: 'Фото устройства' })
		.getByRole('button', { name: /^Открыть фото/ });
const png = (name: string, seed: number) => ({
	name,
	mimeType: 'image/png',
	buffer: tinyPng(seed)
});

/** Ctrl/⌘+V of a picture: the paste event the browser sends, with the file in its clipboard data. */
async function pastePicture(page: Page, seed: number) {
	await page.evaluate(
		(bytes) => {
			const data = new DataTransfer();
			data.items.add(new File([new Uint8Array(bytes)], 'pasted.png', { type: 'image/png' }));
			(document.activeElement ?? document.body).dispatchEvent(
				new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true })
			);
		},
		[...tinyPng(seed)]
	);
}
const rowOf = (page: Page, id: number) =>
	page
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(id), exact: true }) });

async function openOrders(page: Page) {
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
}

/** N on the orders screen: the sheet with «Телефон» focused. */
async function openIntake(page: Page) {
	await page.keyboard.press('n');
	await expect(sheetOf(page)).toBeVisible();
	await expect(phoneOf(page)).toBeFocused();
}

/** The device of an order that can be accepted: type, brand and model. */
async function fillDevice(page: Page, type = 'Телефон') {
	await typeOf(page).fill(type);
	await sheetOf(page)
		.getByRole('combobox', { name: /^Бренд/ })
		.fill('Тест');
	await sheetOf(page)
		.getByRole('combobox', { name: /^Модель/ })
		.fill('Модель 1');
}

/**
 * The device and «Неисправность» field by field with a click, as a person moves: each click closes the
 * suggestions of the field before, so Esc is left for the sheet.
 */
async function fillByHand(page: Page, malfunction: string) {
	const fields: [RegExp, string][] = [
		[/^Тип устройства/, 'Телефон'],
		[/^Бренд/, 'Тест'],
		[/^Модель/, 'Модель 1']
	];
	for (const [name, value] of fields) {
		const box = sheetOf(page).getByRole('combobox', { name });
		await box.click();
		await box.fill(value);
	}
	await malfunctionOf(page).click();
	await expect(sheetOf(page).getByRole('combobox', { expanded: true })).toHaveCount(0);
	await malfunctionOf(page).fill(malfunction);
}

/** «Принят № N» of the toast. */
async function acceptedNumber(page: Page): Promise<number> {
	const text = toastsOf(page).getByText(/^Принят № \d+$/);
	await expect(text).toBeVisible();
	return Number((await text.textContent())?.replace(/\D/g, ''));
}

test.beforeEach(async ({ page }) => {
	await openOrders(page);
});

test('подсветка обязательного поля остаётся при фокусе и исчезает после ввода или при ошибке', async ({
	page
}) => {
	await page.emulateMedia({ reducedMotion: 'reduce', colorScheme: 'light' });
	await openIntake(page);
	const box = (name: RegExp) =>
		sheetOf(page)
			.locator('.mw-box')
			.filter({
				has: page.getByRole('combobox', { name })
			});
	const phone = box(/^Телефон$/);
	const name = box(/^ФИО$/);
	const type = box(/^Тип устройства/);
	const fault = sheetOf(page)
		.locator('.mw-box')
		.filter({ has: page.getByRole('textbox', { name: /^Неисправность/ }) });
	const optional = box(/^Откуда узнали$/);
	const normal = await optional.evaluate((el) => getComputedStyle(el).borderTopColor);
	const surface = await optional.evaluate((el) => getComputedStyle(el).backgroundColor);
	const tint = await name.evaluate((el) => getComputedStyle(el).backgroundColor);
	expect(tint).not.toBe(surface);
	for (const field of [phone, type, fault]) await expect(field).toHaveCSS('background-color', tint);
	const hint = await name.evaluate((el) => getComputedStyle(el).borderTopColor);
	expect(hint).not.toBe(normal);
	await expect(type).toHaveCSS('border-top-color', hint);
	await expect(phone).toHaveCSS('outline-style', 'solid');
	await expect(phone).toHaveCSS('border-top-color', normal);
	await expect(nameOf(page)).not.toHaveAttribute('aria-invalid');
	const dimensions = () =>
		name.evaluate((el) => {
			const s = getComputedStyle(el);
			return [s.width, s.height, s.borderTopWidth];
		});
	const before = await dimensions();
	await nameOf(page).focus();
	await expect(name).toHaveCSS('background-color', tint);
	await expect(phone).toHaveCSS('border-top-color', hint);
	await nameOf(page).fill('Анна');
	await expect(name).toHaveCSS('background-color', surface);
	await expect(phone).toHaveCSS('background-color', surface);
	await phoneOf(page).focus();
	await expect(name).toHaveCSS('border-top-color', normal);
	expect(await dimensions()).toEqual(before);
	await nameOf(page).clear();
	await expect(phone).toHaveCSS('background-color', tint);
	await nameOf(page).fill('Анна');
	await acceptOrderOf(page).click();
	await expect(typeOf(page)).toHaveAttribute('aria-invalid', 'true');
	await expect(type).toHaveCSS('outline-style', 'solid');
	const danger = await type.evaluate((el) => {
		const probe = document.createElement('span');
		probe.style.color = getComputedStyle(el).getPropertyValue('--danger');
		return probe.style.color;
	});
	expect(danger).not.toBe('');
	expect(danger).not.toBe(hint);
	await expect(type).toHaveCSS('border-top-color', danger);
	await expect(type).toHaveCSS('background-color', surface);
	await type.hover();
	await expect(type).toHaveCSS('border-top-color', danger);
	await expect(sheetOf(page).getByText('Укажите тип устройства')).toBeVisible();
	// После заполнения ФИО телефон уже не обязателен, но ошибочный ввод остаётся ошибкой.
	await phoneOf(page).fill('+37529');
	await acceptOrderOf(page).click();
	await expect(phoneOf(page)).toHaveAttribute('aria-invalid', 'true');
	await typeOf(page).focus();
	const checkPhoneHover = async () => {
		await phoneOf(page).hover();
		await phone.evaluate(async (el) => {
			await Promise.all(el.getAnimations().map((animation) => animation.finished));
		});
		await expect(phone).toHaveCSS('border-top-color', danger);
	};
	await expect(phone).not.toHaveClass(/missing/);
	await checkPhoneHover();
	await nameOf(page).clear();
	await typeOf(page).focus();
	await expect(phone).toHaveClass(/missing/);
	await checkPhoneHover();
});

test('N opens intake, a new client order appears in the list', async ({ page, request }) => {
	const name = `Тестов ${uniq('П')}`;
	const phone = uniqPhone();
	const chip = uniq('Чехол');
	await openIntake(page);
	// min(64rem, 100vw − 4rem) at 1280px: 64rem.
	await expect.poll(async () => (await sheetOf(page).boundingBox())?.width).toBe(1024);
	await phoneOf(page).fill(phone);
	await nameOf(page).fill(name);
	await fillDevice(page);
	await malfunctionOf(page).fill('Не заряжается');
	// A value of its own in «Комплектность»: into the order and the dictionary.
	await completenessOf(page).click();
	await completenessOf(page).fill(chip);
	await page.keyboard.press('Enter');
	await expect(tagOf(page, chip)).toBeVisible();
	await expect(completenessOf(page)).toHaveValue('');
	await expect(summaryOf(page)).toContainText('Всё обязательное заполнено');
	// Without sign-in nobody is named as the receiver.
	await expect(sheetOf(page).getByText(/^Приёмщик/)).toHaveCount(0);
	await page.keyboard.press(`${await mod(page)}+Enter`);

	await expect(sheetOf(page)).toBeHidden();
	const id = await acceptedNumber(page);
	await expect(rowOf(page, id)).toContainText(name);
	await toastsOf(page).getByRole('button', { name: 'Открыть' }).click();
	await expect(panelOf(page, id)).toContainText(name);

	const order = await fetchOrder(request, id);
	expect(order.completeness).toBe(chip);
	expect(order.malfunction).toBe('Не заряжается');
	const dictionary = (await (
		await request.get('/api/v1/dictionaries/completeness')
	).json()) as DictionaryItem[];
	expect(dictionary.map((d) => d.value)).toContain(chip);

	// Accepted: the next intake starts empty.
	await page.keyboard.press('Escape');
	await expect(panelOf(page, id)).toBeHidden();
	await openIntake(page);
	await expect(malfunctionOf(page)).toHaveValue('');
	await expect(phoneOf(page)).toHaveValue('');
});

test('кнопка номера рядом с телефоном, исправление ФИО видно сразу после пробела', async ({
	page
}) => {
	await openIntake(page);
	const add = sheetOf(page).getByRole('button', { name: '＋ номер' });
	await expect(add).toBeVisible();
	await sheetOf(page).evaluate(async (el) => {
		await Promise.all(el.getAnimations().map((animation) => animation.finished));
	});
	const phone = await phoneOf(page).boundingBox();
	const button = await add.boundingBox();
	expect(button!.x).toBeGreaterThanOrEqual(phone!.x + phone!.width - 1);
	expect(Math.abs(phone!.y + phone!.height / 2 - button!.y - button!.height / 2)).toBeLessThan(3);
	await add.click();
	await expect(sheetOf(page).getByRole('textbox', { name: 'Номер 2' })).toBeFocused();
	const name = nameOf(page);
	await name.fill('пЕТРОВ');
	await name.press('Space');
	await expect(name).toHaveValue('Петров ');
	await expect(name).toBeFocused();
	await page.keyboard.insertText('пётр иВАНОВИЧ');
	await expect(name).toHaveValue('Петров Пётр иВАНОВИЧ');
	await name.press('Tab');
	await expect(name).toHaveValue('Петров Пётр Иванович');
	await sheetOf(page).getByRole('button', { name: 'Отменить', exact: true }).click();
	await expect(name).toHaveValue('пЕТРОВ пётр иВАНОВИЧ');
	await name.fill('иВАНОВ ');
	await expect(name).toHaveValue('Иванов ');
	await name.selectText();
	await page.keyboard.insertText('Иванов ИП');
	await expect(name).toHaveValue('Иванов ИП');
});

test('приём с клавиатуры прямо из поля ФИО исправляет имя нового клиента', async ({
	page,
	request
}) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, uniq('Перегрев'));
	await nameOf(page).fill('Иванов иВАН иванович');
	await nameOf(page).press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeHidden();
	const order = await fetchOrder(request, await acceptedNumber(page));
	expect((await fetchClient(request, order.client_id)).full_name).toBe('Иванов Иван Иванович');
});

test('исправление ФИО можно отменить после открытия черновика и сохранить исходное имя', async ({
	page,
	request
}) => {
	const typed = 'Петрова-сЁМИНА аННА';
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await nameOf(page).fill(typed);
	await fillByHand(page, uniq('Нет звука'));
	await expect(nameOf(page)).toHaveValue('Петрова-Сёмина Анна');
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();
	await openIntake(page);
	await expect(sheetOf(page).getByText(`Было «${typed}»`)).toBeVisible();
	await sheetOf(page).getByRole('button', { name: 'Отменить', exact: true }).click();
	await expect(nameOf(page)).toHaveValue(typed);
	await acceptOrderOf(page).click();
	await expect(sheetOf(page)).toBeHidden();
	const order = await fetchOrder(request, await acceptedNumber(page));
	expect((await fetchClient(request, order.client_id)).full_name).toBe(typed);
});

test('«Ещё устройство» принимает заказ и оставляет того же клиента для следующего', async ({
	page,
	request
}) => {
	const name = uniq('Клиент');
	const serial = uniq('Серия');
	const sheet = sheetOf(page);
	const imei = sheet.getByRole('textbox', { name: 'IMEI или серийный номер' });
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await nameOf(page).fill(name);
	await fillByHand(page, 'Нет звука');
	await imei.fill(serial);
	await sheet.getByLabel('Пароль', { exact: true }).fill('2580');
	await expect(sheet.getByRole('textbox', { name: 'Пароль' })).toHaveValue('2580');
	await expect(sheet.getByRole('button', { name: 'Нет звука', exact: true })).toBeVisible();
	await prepaymentOf(page).fill('500');
	await photoZoneOf(page).locator('input[type=file]').setInputFiles(png('first.png', 23));
	await expect(photoTilesOf(page)).toHaveCount(1);
	await sheet.getByRole('button', { name: /Ещё устройство/ }).click();

	await expect(sheet.getByRole('region', { name: 'Клиент заказа' })).toContainText(name);
	await expect(typeOf(page)).toBeFocused();
	await expect(typeOf(page)).toHaveValue('');
	await expect(imei).toHaveValue('');
	await expect(sheet.getByLabel('Пароль', { exact: true })).toHaveValue('');
	await expect(sheet.getByRole('button', { name: 'Нет звука', exact: true })).toHaveCount(0);
	await expect(sheet.getByRole('status').filter({ hasText: /Принят № \d+/ })).toBeVisible();
	await expect(malfunctionOf(page)).toHaveValue('');
	await expect(prepaymentOf(page)).toHaveValue('');
	await expect(photoTilesOf(page)).toHaveCount(0);
	await fillDevice(page, 'Ноутбук');
	await malfunctionOf(page).fill('Не включается');
	await acceptOrderOf(page).click();
	await expect(sheet).toBeHidden();

	const result = (await (
		await request.get('/api/v1/orders', { params: { query: name } })
	).json()) as OrderPage;
	expect(result.total).toBe(2);
	const [first, second] = result.items.sort((a, b) => a.id - b.id);
	expect(first).toMatchObject({ serial, malfunction: 'Нет звука', prepayment: 50_000 });
	expect(second).toMatchObject({
		client_id: first!.client_id,
		device_type: 'Ноутбук',
		serial: '',
		malfunction: 'Не включается',
		prepayment: 0
	});
	expect(await (await request.get(`/api/v1/orders/${first!.id}/attachments`)).json()).toHaveLength(
		1
	);
});

test('без AbortSignal.any после «Ещё устройство» можно восстановить черновик и принять второй заказ', async ({
	page,
	request
}) => {
	await page.addInitScript(() => Object.defineProperty(AbortSignal, 'any', { value: undefined }));
	await openOrders(page);
	const name = uniq('Клиент');
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await nameOf(page).fill(name);
	await fillByHand(page, 'Нет звука');
	await sheetOf(page).getByRole('button', { name: 'Ещё устройство' }).click();
	const history = summaryOf(page).getByRole('list', { name: 'Прошлые заказы' });
	await expect(history).toContainText('Тест Модель 1');
	await page.reload();
	await page.getByRole('button', { name: /^Принять/ }).click();
	await expect(sheetOf(page).getByRole('region', { name: 'Клиент заказа' })).toContainText(name);
	await expect(history).toContainText('Тест Модель 1');
	await fillDevice(page, 'Ноутбук');
	await malfunctionOf(page).fill('Не включается');
	await acceptOrderOf(page).click();
	await expect(sheetOf(page)).toBeHidden();
	const data: OrderPage = await (
		await request.get('/api/v1/orders', { params: { query: name } })
	).json();
	expect(data.total).toBe(2);
	expect(data.items.map((order) => order.device_type).sort()).toEqual(['Ноутбук', 'Телефон']);
	expect(data.items[0]!.client_id).toBe(data.items[1]!.client_id);
});

test('«Ещё устройство» проверяет поля, а отмена следующего приёма сохраняет принятый заказ', async ({
	page,
	request
}) => {
	const client = await createClient(request);
	const sheet = sheetOf(page);
	const next = sheet.getByRole('button', { name: /Ещё устройство/ });
	await openIntake(page);
	await nameOf(page).fill(client.full_name);
	await page.getByRole('option').filter({ hasText: client.full_name }).click();
	await next.click();
	await expect(typeOf(page)).toHaveAttribute('aria-invalid', 'true');
	await fillByHand(page, 'Разбит экран');
	await next.click();
	await expect(typeOf(page)).toHaveValue('');
	await expect(summaryOf(page).getByRole('list', { name: 'Прошлые заказы' })).toContainText(
		'Тест Модель 1'
	);
	await expect(typeOf(page)).not.toHaveAttribute('aria-invalid', 'true');
	await typeOf(page).fill('Планшет');
	await sheet.getByRole('button', { name: 'Отмена' }).click();
	await expect(sheet).toBeHidden();
	const result = (await (
		await request.get('/api/v1/orders', { params: { client_id: client.id } })
	).json()) as OrderPage;
	expect(result.items).toMatchObject([{ device_type: 'Телефон', malfunction: 'Разбит экран' }]);
});

test('an existing client is found by a second phone', async ({ page, request }) => {
	const name = `Тестов ${uniq('В')}`;
	const [first, second] = [uniqPhone(), uniqPhone()];
	const past = await createOrder(request, {
		client: {
			new: {
				full_name: name,
				phones: [
					{ phone: first, note: '' },
					{ phone: second, note: 'жена' }
				],
				address: '',
				note: 'Тестовая заметка',
				source: '',
				blacklisted: false
			}
		},
		model: uniq('M')
	});
	await openIntake(page);
	const shown = (phone: string) =>
		`+7 ${phone.slice(2, 5)} ${phone.slice(5, 8)}-${phone.slice(8, 10)}-${phone.slice(10)}`;
	const match = page.getByRole('option').filter({ hasText: name });
	const prefix = second.slice(2, -1);
	for (const start of ['+7 ', '8 ', '']) {
		await phoneOf(page).fill(start + prefix);
		await expect(match).toContainText(shown(second));
		await expect(match).toContainText(name);
	}
	await match.click();

	const chosen = sheetOf(page).getByRole('region', { name: 'Клиент заказа' });
	await expect(chosen).toContainText(name);
	await expect(chosen).toContainText(`${shown(first)} · основной`);
	await expect(chosen).toContainText(`${shown(second)} · жена`);
	await expect(chosen).toContainText('Тестовая заметка');
	const pastOrders = summaryOf(page).getByRole('list', { name: 'Прошлые заказы' });
	await expect(pastOrders).toContainText(`№ ${past.id}`);

	await fillDevice(page, 'Ноутбук');
	await malfunctionOf(page).fill('Не включается');
	await acceptOrderOf(page).click();
	const id = await acceptedNumber(page);
	expect((await fetchOrder(request, id)).client_id).toBe(past.client_id);
});

test('repeat intake uses only the device from the chosen past order', async ({ page, request }) => {
	const client = await createClient(request);
	const past = await createOrder(request, {
		client: { existing: client.id },
		device_type: 'Планшет',
		brand: uniq('Марка'),
		model: uniq('Модель'),
		serial: uniq('Серия'),
		color: 'Синий',
		malfunction: 'Разбит экран',
		estimate_from: 50000,
		prepayment: 10000
	});
	await patchOrder(request, past.id, { work_done: 'Замена экрана', final_price: 60000 });
	for (let i = 0; i < 5; i++) {
		await createOrder(request, { client: { existing: client.id }, model: uniq('Другая') });
	}

	await openIntake(page);
	await nameOf(page).fill(client.full_name);
	await page.getByRole('option').filter({ hasText: client.full_name }).click();
	const history = summaryOf(page).getByRole('list', { name: 'Прошлые заказы' });
	const entry = history.getByRole('listitem').filter({ hasText: past.model });
	await expect(history.getByRole('listitem')).toHaveCount(5);
	await expect(entry).toHaveCount(0);
	const more = summaryOf(page).getByRole('button', { name: 'Показать ещё' });
	await expect(more).toBeVisible();
	const secondPage = (url: URL) =>
		url.pathname === '/api/v1/orders' &&
		url.searchParams.get('client_id') === String(client.id) &&
		url.searchParams.get('offset') === '5';
	await page.route(secondPage, (route) => route.abort(), { times: 1 });
	await more.click();
	const retry = summaryOf(page).getByRole('button', { name: 'Повторить' });
	await expect(retry).toBeVisible();
	await expect(history.getByRole('listitem')).toHaveCount(5);
	await retry.click();
	await expect(history.getByRole('listitem')).toHaveCount(6);
	await expect(more).toHaveCount(0);
	await entry.getByRole('button', { name: new RegExp(past.model) }).hover();
	const preview = page.getByRole('group', { name: `Сводка заказа № ${past.id}` });
	await expect(preview.getByText('Итого за заказ')).toBeVisible();
	await expect(preview.getByText('600 ₽', { exact: true })).toBeVisible();
	await expect(preview.getByText('Предоплата', { exact: true })).toBeVisible();
	await expect(preview.getByText('100 ₽', { exact: true })).toBeVisible();
	await page.mouse.move(0, 0);
	await expect(preview).toBeHidden();
	const reuse = entry.getByRole('button', { name: 'Скопировать модель', exact: true });
	await expect(reuse).toBeVisible();
	await malfunctionOf(page).fill('Не работает камера');
	await reuse.click();
	await expect(typeOf(page)).toHaveValue(past.device_type);
	await expect(sheetOf(page).getByRole('combobox', { name: /^Бренд/ })).toHaveValue(past.brand);
	await expect(sheetOf(page).getByRole('combobox', { name: /^Модель/ })).toHaveValue(past.model);
	await expect(malfunctionOf(page)).toHaveValue('Не работает камера');

	await entry.getByRole('button', { name: new RegExp(`^№ ${past.id} ·`) }).click();
	await expect(panelOf(page, past.id)).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panelOf(page, past.id)).toBeHidden();
	await page.keyboard.press('n');
	await expect(typeOf(page)).toHaveValue(past.device_type);
	await acceptOrderOf(page).click();
	const id = await acceptedNumber(page);
	expect(id).not.toBe(past.id);
	expect(await fetchOrder(request, id)).toMatchObject({
		client_id: client.id,
		device_type: past.device_type,
		brand: past.brand,
		model: past.model,
		serial: '',
		color: '',
		malfunction: 'Не работает камера',
		estimate_from: null,
		prepayment: 0,
		work_done: '',
		final_price: null
	});
});

test('a late history response cannot replace the selected client’s orders', async ({
	page,
	request
}) => {
	const first = await createClient(request);
	const second = await createClient(request);
	const oldOrder = await createOrder(request, {
		client: { existing: first.id },
		model: uniq('Прежняя')
	});
	for (let i = 0; i < 5; i++) {
		await createOrder(request, { client: { existing: first.id }, model: uniq('Позднее') });
	}
	const current = await createOrder(request, {
		client: { existing: second.id },
		model: uniq('Нужная')
	});
	const historyOf = (id: number, offset: number) => (url: URL) =>
		url.pathname === '/api/v1/orders' &&
		url.searchParams.get('client_id') === String(id) &&
		Number(url.searchParams.get('offset')) === offset;
	const held = Promise.withResolvers<Route>();
	await page.route(historyOf(first.id, 5), (route) => held.resolve(route));
	await page.route(historyOf(second.id, 0), (route) => route.abort(), { times: 1 });

	await openIntake(page);
	async function select(name: string) {
		await nameOf(page).fill(name);
		await page.getByRole('option').filter({ hasText: name }).click();
	}
	await select(first.full_name);
	const summary = summaryOf(page);
	const history = summary.getByRole('list', { name: 'Прошлые заказы' });
	await expect(history.getByRole('listitem')).toHaveCount(5);
	await summary.getByRole('button', { name: 'Показать ещё' }).click();
	const pending = await held.promise;
	const response = await pending.fetch();
	await sheetOf(page).getByRole('button', { name: 'Другой клиент' }).click();
	await expect(history).toHaveCount(0);
	await select(second.full_name);
	await summary.getByRole('button', { name: 'Повторить' }).click();
	await expect(history).toContainText(current.model);
	await pending.fulfill({ response });
	await expect(history.getByRole('listitem')).toHaveCount(1);
	await expect(history).not.toContainText(oldOrder.model);
	await history.getByRole('button', { name: 'Скопировать модель' }).click();
	await expect(sheetOf(page).getByRole('combobox', { name: /^Модель/ })).toHaveValue(current.model);
});

test('a name fragment offers the client with their phone and Enter selects them', async ({
	page,
	request
}) => {
	const marker = uniq('Пётр');
	const client = await createClient(request, { full_name: `Тестов ${marker} Иванович` });
	await openIntake(page);
	const field = nameOf(page);
	await field.fill(marker.toLowerCase().replace('ё', 'е'));
	const match = page.getByRole('option').filter({ hasText: client.full_name });
	await expect(match).toBeVisible();
	await expect(match).toContainText(client.phones[0]!.phone.slice(-2));
	await field.press('Enter');
	await expect(sheetOf(page).getByRole('region', { name: 'Клиент заказа' })).toContainText(
		client.full_name
	);
	await expect(typeOf(page)).toBeFocused();
});

test('приём сохраняет новое ФИО и телефон у выбранного клиента вместе с черновиком заказа', async ({
	page,
	request
}) => {
	const marker = uniq('Петров');
	const client = await createClient(request, { full_name: marker + ' Иван' });
	const name = uniq('Сидоров') + ' Иван';
	const phone = uniqPhone();
	const problem = uniq('Микрофон');
	await openIntake(page);
	await nameOf(page).fill(marker);
	await page.getByRole('option').filter({ hasText: client.full_name }).click();
	await fillByHand(page, problem);
	const chosen = sheetOf(page).getByRole('region', { name: 'Клиент заказа' });
	const edit = chosen.getByRole('button', { name: /Изменить данные клиента/ });
	await edit.click();
	const card = page.getByRole('dialog', { name: 'Изменить данные клиента' });
	await expect(card.getByRole('textbox', { name: 'ФИО' })).toBeFocused();
	await card.getByRole('textbox', { name: 'ФИО' }).fill(name);
	const number = card.getByRole('textbox', { name: 'Телефон', exact: true });
	await number.fill(phone);
	const key = await mod(page);
	await page.keyboard.down(key);
	await page.keyboard.down('Enter');
	await expect(card).toBeHidden();
	await expect(edit).toBeFocused();
	// Удержание клавиш после возврата в форму не должно принять заказ.
	await page.keyboard.down('Enter');
	await page.keyboard.up('Enter');
	await page.keyboard.up(key);
	await expect(acceptOrderOf(page)).toBeEnabled();
	expect(await ordersWith(request, problem)).toBe(0);
	await expect(chosen).toContainText(name);
	await expect(chosen).toContainText(
		`+7 911 ${phone.slice(5, 8)}-${phone.slice(8, 10)}-${phone.slice(10)}`
	);
	await expect(typeOf(page)).toHaveValue('Телефон');
	await expect(malfunctionOf(page)).toHaveValue(problem);
	const updated = await fetchClient(request, client.id);
	expect(updated.full_name).toBe(name);
	expect(updated.phones[0]!.phone).toBe(phone.slice(1));
	await acceptOrderOf(page).click();
	const order = await fetchOrder(request, await acceptedNumber(page));
	expect(order.client_id).toBe(client.id);
	expect(order.malfunction).toBe(problem);
});

test('«Новый клиент» keeps the typed phone for manual entry', async ({ page, request }) => {
	const phone = uniqPhone();
	await createOrder(request, { phone, model: uniq('M') });
	await openIntake(page);
	await phoneOf(page).fill(phone);
	await page.getByRole('option', { name: 'Новый клиент', exact: true }).click();
	await expect(page.getByRole('listbox')).toHaveCount(0);
	await expect(nameOf(page)).toBeVisible();
	await expect(phoneOf(page)).toHaveValue(new RegExp(`${phone.slice(-2)}$`));
});

test('Ctrl/⌘+Enter принимает видимую модель, даже если выделена более длинная подсказка', async ({
	page,
	request
}) => {
	const model = uniq('Модель');
	await createOrder(request, { model: model + ' Pro' });
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await nameOf(page).fill(uniq('Приём'));
	await fillDevice(page, 'Смартфон');
	await malfunctionOf(page).fill('Не заряжается');
	const field = sheetOf(page).getByRole('combobox', { name: /^Модель/ });
	await field.fill(model);
	await expect(page.getByRole('option', { name: model + ' Pro', exact: true })).toBeVisible();
	await field.press(`${await mod(page)}+Enter`);
	expect((await fetchOrder(request, await acceptedNumber(page))).model).toBe(model);
});

test('a click opens device suggestions before typing, and the brand narrows models', async ({
	page,
	request
}) => {
	const brand = uniq('Бренд');
	const model = uniq('Модель');
	const other = uniq('Другая');
	const otherBrand = uniq('Марка');
	await createOrder(request, { brand, model });
	await createOrder(request, { brand: otherBrand, model: other });
	await openIntake(page);
	const type = typeOf(page);
	await type.click();
	await expect(page.getByRole('option', { name: 'Ноутбук', exact: true })).toBeVisible();
	await type.fill('ноут');
	await page.getByRole('option', { name: 'Ноутбук', exact: true }).click();
	await expect(type).toHaveValue('Ноутбук');
	const brandField = sheetOf(page).getByRole('combobox', { name: /^Бренд/ });
	const modelField = sheetOf(page).getByRole('combobox', { name: /^Модель/ });
	await brandField.fill(otherBrand);
	await modelField.click();
	await expect(page.getByRole('option', { name: other, exact: true })).toBeVisible();
	const waiting = page.waitForRequest((req) => {
		const url = new URL(req.url());
		return url.pathname.endsWith('/orders/values') && url.searchParams.get('brand') === brand;
	});
	let release!: () => void;
	const paused = new Promise<void>((done) => (release = done));
	await page.route(
		(url) => url.searchParams.get('brand') === brand,
		async (route) => {
			await paused;
			await route.continue();
		}
	);
	await brandField.fill(brand);
	await modelField.click();
	try {
		await waiting;
		await expect(page.getByRole('option', { name: other, exact: true })).toHaveCount(0);
	} finally {
		release();
	}
	await page.getByRole('option', { name: model, exact: true }).click();
	await expect(modelField).toHaveValue(model);
});

test('fault badges and the description stay in sync through acceptance', async ({
	page,
	request
}) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillDevice(page);
	const field = malfunctionOf(page);
	const badge = (name: string) => sheetOf(page).getByRole('button', { name, exact: true });
	await expect(badge('Не включается')).toHaveCount(0);
	await field.click();
	await expect(badge('Не включается')).toBeVisible();
	await prepaymentOf(page).focus();
	await expect(badge('Не включается')).toBeVisible();
	// Подсказка склада над полем может сдвинуть кнопки между нажатием и отпусканием мыши.
	await expect(
		sheetOf(page).getByText(/^(На складе нет позиций для этой модели|Совместимые запчасти · )/)
	).toBeVisible();
	await badge('Не включается').click();
	await expect(field).toHaveValue('Не включается');
	await badge('Нет звука').click();
	await expect(field).toHaveValue('Не включается, Нет звука');
	await field.fill('Не включается после падения, Нет звука');
	await expect(badge('Не включается')).toHaveAttribute('aria-pressed', 'false');
	await expect(badge('Нет звука')).toHaveAttribute('aria-pressed', 'true');
	await badge('Нет звука').click();
	await expect(field).toHaveValue('Не включается после падения');
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	expect((await fetchOrder(request, await acceptedNumber(page))).malfunction).toBe(
		'Не включается после падения'
	);
});

test('draft survives a reload', async ({ page }) => {
	await openIntake(page);
	await phoneOf(page).fill('70001234567');
	await malfunctionOf(page).fill('Разбит экран');
	await prepaymentOf(page).click();
	// An amount typed right before Esc is kept too.
	await page.keyboard.type('1500');
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();

	await page.reload();
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	await expect(malfunctionOf(page)).toHaveValue('Разбит экран');
	await expect(sheetOf(page).getByRole('button', { name: /\+7/ })).toBeVisible();
	await expect(phoneOf(page)).toHaveValue('000 123-45-67');
	await expect(prepaymentOf(page)).toHaveValue(/^1\s500$/);

	// «Отмена» drops the draft.
	await sheetOf(page).getByRole('button', { name: 'Отмена' }).click();
	await expect(sheetOf(page)).toBeHidden();
	await page.reload();
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await openIntake(page);
	await expect(malfunctionOf(page)).toHaveValue('');
});

test('missing required fields block «Принять» and are listed', async ({ page }) => {
	await openIntake(page);
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeVisible();
	await expect(summaryOf(page)).toContainText(
		'Не заполнено: Телефон или ФИО, Тип устройства, Бренд, Модель, Неисправность'
	);
	await expect(phoneOf(page)).toHaveAttribute('aria-invalid', 'true');
	await expect(typeOf(page)).toHaveAttribute('aria-invalid', 'true');
	await expect(malfunctionOf(page)).toHaveAttribute('aria-invalid', 'true');
	await expect(phoneOf(page)).toBeFocused();

	// The button says the same and takes focus to the first field left.
	await phoneOf(page).fill(uniqPhone());
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	await expect(typeOf(page)).toBeFocused();
	await expect(summaryOf(page)).toContainText(
		'Не заполнено: Тип устройства, Бренд, Модель, Неисправность'
	);
	await expect(toastsOf(page)).not.toContainText('Принят');
});

test('после Tab ввод с клавиатуры заменяет всю сумму в поле «Оценка до»', async ({ page }) => {
	await openIntake(page);
	const sheet = sheetOf(page);
	const estimate = sheet.getByRole('textbox', { name: 'Оценка до' });
	const original = '12345,67';
	await estimate.fill(original);
	await sheet.getByRole('textbox', { name: 'Оценка от' }).focus();
	await expect(estimate).toHaveValue(/^12\s345,67$/);

	await page.keyboard.press('Tab');
	await expect(estimate).toBeFocused();
	await expect(estimate).toHaveValue(original);
	await expect(estimate).toHaveJSProperty('selectionStart', 0);
	await expect(estimate).toHaveJSProperty('selectionEnd', original.length);
	await page.keyboard.type('98,76');
	await expect(estimate).toHaveValue('98,76');
});

test('a wrong amount blocks «Принять» until fixed', async ({ page }) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillDevice(page);
	await malfunctionOf(page).fill('Не включается');
	const prepayment = prepaymentOf(page);
	await prepayment.fill('15O0');
	await malfunctionOf(page).focus();
	await expect(summaryOf(page)).toContainText('Неверная сумма: Предоплата');
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeVisible();
	await expect(prepayment).toBeFocused();
	await expect(prepayment).toHaveAttribute('aria-invalid', 'true');

	await prepayment.fill('1500');
	await sheetOf(page).getByRole('radio', { name: 'Карта' }).check();
	await sheetOf(page).getByLabel('Время оплаты').fill('00:00');
	await expect(summaryOf(page).getByText(/^Неверная сумма/)).toHaveCount(0);
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeHidden();
	const order = await fetchOrder(page.request, await acceptedNumber(page));
	expect(order.prepayment).toBe(150_000);
	const payments = await page.request.get(`/api/v1/orders/${order.id}/payments`);
	expect((await payments.json()).payments).toEqual([
		expect.objectContaining({ payment_method: 'card', payment_time: '00:00:00', amount: 150_000 })
	]);
});

test('no connection: «Принять» keeps the draft and says why above the button', async ({ page }) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillDevice(page);
	await malfunctionOf(page).fill('Не включается');
	await page.route('**/api/v1/orders', (route) =>
		route.request().method() === 'POST' ? route.abort() : route.fallback()
	);
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page).getByRole('alert')).toContainText('нет связи с сервером');
	await expect(malfunctionOf(page)).toHaveValue('Не включается');
	// The form was inert while the order was on its way: the field it was sent from has focus again.
	await expect(malfunctionOf(page)).toBeFocused();
	// The message is about what was sent: any edit hides it.
	await malfunctionOf(page).fill('Не включается совсем');
	await expect(sheetOf(page).getByRole('alert')).toHaveCount(0);

	await page.unroute('**/api/v1/orders');
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeHidden();
	await acceptedNumber(page);
});

/** POST of a new order waits until the test lets it go; the count of those sent. */
async function holdOrders(page: Page) {
	let letGo: () => void = () => {};
	const held = new Promise<void>((resolve) => (letGo = resolve));
	let posts = 0;
	await page.route('**/api/v1/orders', async (route) => {
		if (route.request().method() !== 'POST') return route.fallback();
		posts += 1;
		await held;
		// The page may have called it off meanwhile.
		await route.fallback().catch(() => {});
	});
	const answered = page.waitForResponse(
		(r) => r.request().method() === 'POST' && new URL(r.url()).pathname === '/api/v1/orders'
	);
	// A test that calls the order off never sees the answer.
	answered.catch(() => {});
	return { letGo, answered, posts: () => posts };
}

/** A filled sheet whose «Принять» is on its way, then Esc and N: the sheet waits for that order. */
async function acceptEscReopen(page: Page, marker: string) {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, marker);
	const held = await holdOrders(page);
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page).getByText('Принимаю…')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();
	await openIntake(page);
	await expect(malfunctionOf(page)).toHaveValue(marker);
	await expect(sheetOf(page).getByText('Принимаю…')).toBeVisible();
	// «Принять» sends nothing while that order is on its way.
	await page.keyboard.press(`${await mod(page)}+Enter`);
	return held;
}

async function ordersWith(request: APIRequestContext, marker: string): Promise<number> {
	const found = (await (
		await request.get(`/api/v1/orders?query=${encodeURIComponent(marker)}`)
	).json()) as OrderPage;
	return found.total;
}

const commentOf = (page: Page) =>
	sheetOf(page).getByRole('textbox', { name: 'Комментарий (только для сервиса)' });
const acceptedNote = (page: Page, id?: number) =>
	sheetOf(page).getByText(
		id === undefined ? /^Заказ № \d+ уже принят\./ : new RegExp(`^Заказ № ${id} уже принят\\.`)
	);

test('Esc and N while «Принять» is on its way, nothing changed: the answer closes the sheet, one order', async ({
	page,
	request
}) => {
	const marker = uniq('Не включается');
	const held = await acceptEscReopen(page, marker);
	held.letGo();
	await held.answered;
	await expect(sheetOf(page)).toBeHidden();
	await acceptedNumber(page);
	// The accepted draft is gone: the next intake is empty, «Принять» asks for the fields.
	await openIntake(page);
	await expect(malfunctionOf(page)).toHaveValue('');
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(summaryOf(page)).toContainText('Не заполнено');
	expect(held.posts()).toBe(1);
	expect(await ordersWith(request, marker)).toBe(1);
});

test('Esc and N while «Принять» is on its way, then an edit: the draft stays and says it is accepted', async ({
	page,
	request
}) => {
	const marker = uniq('Не включается');
	const held = await acceptEscReopen(page, marker);
	await commentOf(page).fill('Позвонить вечером');
	held.letGo();
	await held.answered;

	// The answer is about the earlier opening: this one stays as it is and says what happened.
	await expect(acceptedNote(page)).toBeVisible();
	await expect(sheetOf(page).getByText('Принимаю…')).toHaveCount(0);
	await expect(malfunctionOf(page)).toHaveValue(marker);
	await expect(commentOf(page)).toHaveValue('Позвонить вечером');
	// It still says so after Esc and N.
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();
	await openIntake(page);
	await expect(acceptedNote(page)).toBeVisible();
	await expect(commentOf(page)).toHaveValue('Позвонить вечером');
	expect(held.posts()).toBe(1);
	expect(await ordersWith(request, marker)).toBe(1);

	// «Отмена» clears it for the next client.
	await sheetOf(page).getByRole('button', { name: 'Отмена' }).click();
	await openIntake(page);
	await expect(malfunctionOf(page)).toHaveValue('');
	await expect(acceptedNote(page)).toHaveCount(0);
});

test('an edit after N, then Esc before the answer: the next N says the draft is accepted', async ({
	page,
	request
}) => {
	const marker = uniq('Не включается');
	const held = await acceptEscReopen(page, marker);
	// The name edited (5.1 lost the mark then): still the same attempt, the mark holds.
	await nameOf(page).fill('Тестов Пётр');
	await commentOf(page).fill('Позвонить вечером');
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();
	held.letGo();
	const id = await acceptedNumber(page);
	await openIntake(page);
	await expect(acceptedNote(page, id)).toBeVisible();
	await expect(malfunctionOf(page)).toHaveValue(marker);
	await expect(nameOf(page)).toHaveValue('Тестов Пётр');
	await expect(commentOf(page)).toHaveValue('Позвонить вечером');
	expect(await ordersWith(request, marker)).toBe(1);

	// «Принять» of this draft is the same attempt: the same order, not a second one, and the sheet keeps
	// the changes it does not have.
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page).getByText('Принимаю…')).toHaveCount(0);
	await expect(acceptedNote(page, id)).toBeVisible();
	await expect(nameOf(page)).toHaveValue('Тестов Пётр');
	expect(await ordersWith(request, marker)).toBe(1);
	await sheetOf(page).getByRole('button', { name: 'Отмена' }).click();
	await openIntake(page);
	await expect(malfunctionOf(page)).toHaveValue('');
	await expect(acceptedNote(page)).toHaveCount(0);
});

test('Esc while «Принять» is on its way: the accepted draft is not offered again', async ({
	page,
	request
}) => {
	const marker = uniq('Не заряжается');
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, marker);
	const held = await holdOrders(page);
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();
	held.letGo();
	const id = await acceptedNumber(page);
	expect((await fetchOrder(request, id)).malfunction).toBe(marker);
	await openIntake(page);
	await expect(malfunctionOf(page)).toHaveValue('');
});

test('no answer to «Принять» in 30 s: the sheet says so and can be used again', async ({
	page
}) => {
	const marker = uniq('Не включается');
	await page.clock.install();
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, marker);
	const held = await holdOrders(page);
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page).getByText('Принимаю…')).toBeVisible();
	await expect(sheetOf(page).getByRole('button', { name: 'Отмена' })).toBeDisabled();
	await page.clock.fastForward(30_000);
	await expect(sheetOf(page).getByRole('alert')).toHaveText(
		'Не удалось принять: нет ответа от сервера. Введённое сохранено — нажмите «Принять» ещё раз, второго заказа не будет'
	);
	await expect(sheetOf(page).getByText('Принимаю…')).toHaveCount(0);
	await expect(sheetOf(page).getByRole('button', { name: 'Отмена' })).toBeEnabled();
	await expect(malfunctionOf(page)).toHaveValue(marker);
	held.letGo();
});

/**
 * The first POST of a new order reaches the server, which makes the order, but its answer comes only
 * after the page has stopped waiting; the next ones go as usual. The count of those sent.
 */
async function answerLate(page: Page) {
	let letGo: () => void = () => {};
	const held = new Promise<void>((resolve) => (letGo = resolve));
	let posts = 0;
	await page.route('**/api/v1/orders', async (route) => {
		if (route.request().method() !== 'POST') return route.fallback();
		posts += 1;
		if (posts > 1) return route.fallback();
		const response = await route.fetch();
		await held;
		// The page has called it off meanwhile.
		await route.fulfill({ response }).catch(() => {});
	});
	return { letGo, posts: () => posts };
}

/** A filled sheet whose «Принять» got no answer in 30 s, although the server made the order. */
async function acceptWithoutAnswer(
	page: Page,
	request: APIRequestContext,
	marker: string,
	nextDevice = false
) {
	await page.clock.install();
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, marker);
	const late = await answerLate(page);
	if (nextDevice) await sheetOf(page).getByRole('button', { name: 'Ещё устройство' }).click();
	else await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect.poll(() => ordersWith(request, marker)).toBe(1);
	await page.clock.fastForward(30_000);
	await expect(sheetOf(page).getByRole('alert')).toContainText('нет ответа от сервера');
	return late;
}

test('смена клиента после потерянного ответа сбрасывает разовую наклейку', async ({
	page,
	request
}) => {
	const other = await createClient(request);
	const late = await acceptWithoutAnswer(page, request, uniq('Нет звука'));
	late.letGo();
	const options = sheetOf(page).getByRole('button', { name: 'Варианты приёма' });
	const sticker = page.getByRole('menuitemcheckbox', { name: 'Наклейка' });
	await options.click();
	await sticker.click();
	await expect(sticker).toBeChecked();
	await page.keyboard.press('Escape');
	await phoneOf(page).fill(other.phones[0]!.phone);
	await expect(page.getByRole('option').filter({ hasText: other.full_name })).toBeVisible();
	await phoneOf(page).press('Enter');
	await expect(typeOf(page)).toBeFocused();
	await options.click();
	await expect(sticker).not.toBeChecked();
	await expect(page.getByRole('menuitem', { name: 'Только наклейка' })).toHaveCount(0);
});

test('«Ещё устройство» с клавиатуры после потери ответа не дублирует заказ и сохраняет новый черновик', async ({
	page,
	request
}) => {
	const marker = uniq('Замена экрана');
	const late = await acceptWithoutAnswer(page, request, marker, true);
	await expect(sheetOf(page).getByRole('alert')).toContainText('«Ещё устройство»');
	await page.keyboard.press(`${await mod(page)}+Shift+Enter`);
	await expect(typeOf(page)).toHaveValue('');
	await expect(typeOf(page)).toBeFocused();
	late.letGo();
	expect(await ordersWith(request, marker)).toBe(1);
	await typeOf(page).fill('Планшет');
	await page.reload();
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	await expect(sheetOf(page).getByRole('region', { name: 'Клиент заказа' })).toBeVisible();
	await expect(typeOf(page)).toHaveValue('Планшет');
	await expect(malfunctionOf(page)).toHaveValue('');
});

test('«Принять» again after no answer gets the order the server made, not a second one', async ({
	page,
	request
}) => {
	const marker = uniq('Не включается');
	const late = await acceptWithoutAnswer(page, request, marker);
	// Until it is known whether the order is there, photos would not go to it: none are taken.
	await expect(sheetOf(page).getByText(/^Пока неясно, принят ли заказ/)).toBeVisible();
	await expect(sheetOf(page).getByRole('button', { name: 'Снять камерой' })).toBeDisabled();
	await expect(sheetOf(page).getByRole('button', { name: 'Выбрать файлы' })).toBeDisabled();
	await pastePicture(page, 7);
	await expect(sheetOf(page).getByText('0 из 10')).toBeVisible();
	await expect(sheetOf(page).getByText('Загружаю…')).toHaveCount(0);

	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeHidden();
	// The server had the order from the first attempt: the toast says so (X-MW-Replayed).
	const replayed = toastsOf(page).getByText(/^Заказ № \d+ уже был принят$/);
	await expect(replayed).toBeVisible();
	const id = Number((await replayed.textContent())?.replace(/\D/g, ''));
	late.letGo();
	expect(late.posts()).toBe(2);
	expect(await ordersWith(request, marker)).toBe(1);
	expect((await fetchOrder(request, id)).malfunction).toBe(marker);
});

test('«Принять» again after no answer and an edit: the order is that of the first attempt, the sheet says so and prints nothing', async ({
	page,
	request
}) => {
	const marker = uniq('Не включается');
	const late = await acceptWithoutAnswer(page, request, marker);
	await commentOf(page).fill('Позвонить вечером');
	await sheetOf(page).getByRole('button', { name: 'Варианты приёма' }).click();
	await page.getByRole('menuitem', { name: /^1 акт/ }).click();
	const note = acceptedNote(page);
	await expect(note).toHaveText(
		/^Заказ № \d+ уже принят\. Изменения после первой попытки в него не попали — откройте заказ и внесите их там/
	);
	await expect(commentOf(page)).toHaveValue('Позвонить вечером');
	late.letGo();
	expect(await ordersWith(request, marker)).toBe(1);
	const id = Number((await note.textContent())?.match(/№ (\d+)/)?.[1]);
	expect((await fetchOrder(request, id)).internal_comment).toBe('');
	// «Открыть»: the order, where the changes go.
	await sheetOf(page).getByRole('button', { name: 'Открыть' }).click();
	await expect(sheetOf(page)).toBeHidden();
	await expect(panelOf(page, id)).toBeVisible();
	await expect(page.getByRole('dialog', { name: /^Акт приёма/ })).toHaveCount(0);
});

for (const by of ['телефону', 'международному телефону', 'ФИО']) {
	test(`После потери ответа выбор клиента по ${by} сохраняет единственный заказ`, async ({
		page,
		request
	}) => {
		const marker = uniq('Не включается');
		const name = `Тестов ${uniq('Н')}`;
		await page.clock.install();
		await openIntake(page);
		if (by === 'телефону') await phoneOf(page).fill(uniqPhone());
		if (by === 'международному телефону')
			await phoneOf(page).pressSequentially('+120255501' + uniqPhone().slice(-2));
		await nameOf(page).fill(name);
		await fillByHand(page, marker);
		const late = await answerLate(page);
		await page.keyboard.press(`${await mod(page)}+Enter`);
		await expect.poll(() => ordersWith(request, marker)).toBe(1);
		await page.clock.fastForward(30_000);
		await expect(sheetOf(page).getByRole('alert')).toContainText('нет ответа от сервера');
		// Esc, a look at the list, N: the phone finds the client the first attempt made.
		await page.keyboard.press('Escape');
		await expect(sheetOf(page)).toBeHidden();
		late.letGo();
		await openIntake(page);
		if (by === 'ФИО') await nameOf(page).click();
		await page.getByRole('option').filter({ hasText: name }).click();
		await page.keyboard.press(`${await mod(page)}+Enter`);
		// The same attempt: the order of the first one, not a second order.
		await expect(acceptedNote(page).or(toastsOf(page).getByText(/^Принят № \d+$/))).toBeVisible();
		expect(await ordersWith(request, marker)).toBe(1);
	});
}

test('the order of the attempt was deleted meanwhile: «Принять» says so, the next one is a new order', async ({
	page,
	request
}) => {
	const marker = uniq('Не включается');
	const late = await acceptWithoutAnswer(page, request, marker);
	const made = (
		(await (
			await request.get(`/api/v1/orders?query=${encodeURIComponent(marker)}`)
		).json()) as OrderPage
	).items[0]!.id;
	await deleteOrder(request, made);

	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page).getByRole('alert')).toContainText(
		'этот приём уже был удалён — начните новый'
	);
	await expect(malfunctionOf(page)).toHaveValue(marker);
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeHidden();
	const id = await acceptedNumber(page);
	late.letGo();
	expect(id).not.toBe(made);
	expect((await fetchOrder(request, id)).malfunction).toBe(marker);
});

for (const method of ['chosen', 'dropped'] as const) {
	test(`a photo ${method} in intake goes to the accepted order`, async ({ page, request }) => {
		await openIntake(page);
		await phoneOf(page).fill(uniqPhone());
		await fillDevice(page);
		await malfunctionOf(page).fill('Разбит экран');
		const photo = png('a.png', 1);
		if (method === 'dropped') await photoZoneOf(page).drop({ files: photo });
		else await photoZoneOf(page).locator('input[type=file]').setInputFiles(photo);
		await expect(photoTilesOf(page)).toHaveCount(1);
		await expect(sheetOf(page).getByText('1 из 10')).toBeVisible();
		await sheetOf(page)
			.getByRole('button', { name: /^Принять/ })
			.click();
		const id = await acceptedNumber(page);
		const photos = (await (await request.get(`/api/v1/orders/${id}/attachments`)).json()) as {
			kind: string;
		}[];
		expect(photos.map((p) => p.kind)).toEqual(['photo']);
		// The next intake is a new draft: no photos.
		await openIntake(page);
		await expect(sheetOf(page).getByText('0 из 10')).toBeVisible();
		await expect(photoTilesOf(page)).toHaveCount(0);
	});
}

test('a photo deleted just before «Принять» is not in the order, and its history has no deletion', async ({
	page,
	request
}) => {
	await page.clock.install();
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillDevice(page);
	await malfunctionOf(page).fill(uniq('Разбит экран'));
	await photoZoneOf(page)
		.locator('input[type=file]')
		.setInputFiles([png('keep.png', 41), png('gone.png', 42)]);
	await expect(photoTilesOf(page)).toHaveCount(2);
	// Which went first: the deletion of the draft's photo or the order.
	const sent: string[] = [];
	page.on('request', (r) => {
		if (r.method() === 'POST' && new URL(r.url()).pathname === '/api/v1/orders') sent.push('order');
	});
	page.on('requestfinished', (r) => {
		if (r.method() === 'DELETE' && r.url().includes('/api/v1/attachments/')) sent.push('delete');
	});
	await sheetOf(page)
		.getByRole('button', { name: /^Удалить фото: gone\./ })
		.click();
	await expect(photoTilesOf(page)).toHaveCount(1);
	// At once, while «Фото удалено · Отменить» is still there (6 s).
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	const id = await acceptedNumber(page);
	expect(sent).toEqual(['delete', 'order']);
	const photos = (await (await request.get(`/api/v1/orders/${id}/attachments`)).json()) as {
		name: string;
	}[];
	// The server keeps a photo as JPEG: «keep.png» is «keep.jpg».
	expect(photos.map((p) => p.name.replace(/\..*$/, ''))).toEqual(['keep']);
	// Nothing is left to undo, and nothing is deleted from the order later.
	await expect(toastsOf(page).getByText('Фото удалено')).toHaveCount(0);
	await page.clock.fastForward(30_000);
	await page.waitForTimeout(300);
	expect(sent).toEqual(['delete', 'order']);
	const history = (await (await request.get(`/api/v1/orders/${id}/history`)).json()) as {
		items: { action: string }[];
	};
	expect(history.items.map((e) => e.action)).not.toContain('attachment.deleted');
	expect(
		((await (await request.get(`/api/v1/orders/${id}/attachments`)).json()) as unknown[]).length
	).toBe(1);
});

test('a deletion refused at «Принять» stops it: the photo is back, «Принять» again takes it along', async ({
	page,
	request
}) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillDevice(page);
	await malfunctionOf(page).fill(uniq('Разбит экран'));
	await photoZoneOf(page)
		.locator('input[type=file]')
		.setInputFiles([png('keep.png', 43), png('stays.png', 44)]);
	await expect(photoTilesOf(page)).toHaveCount(2);
	const refused = (url: URL) => url.pathname.startsWith('/api/v1/attachments/');
	await page.route(refused, (route) =>
		route.request().method() === 'DELETE'
			? route.fulfill({
					status: 500,
					json: {
						code: 'internal',
						message: 'Сбой',
						fields: [],
						current_version: null,
						permission: null,
						retry_after_secs: null,
						diagnostics: []
					}
				})
			: route.fallback()
	);
	const orders: string[] = [];
	page.on('request', (r) => {
		if (r.method() === 'POST' && new URL(r.url()).pathname === '/api/v1/orders')
			orders.push(r.url());
	});
	await sheetOf(page)
		.getByRole('button', { name: /^Удалить фото: stays\./ })
		.click();
	await expect(photoTilesOf(page)).toHaveCount(1);
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	// The order does not go: the photo is back, the sheet says what to do.
	await expect(
		sheetOf(page).getByText('Не удалось удалить фото — уберите его ещё раз или примите с ним')
	).toBeVisible();
	await expect(sheetOf(page)).toBeVisible();
	await expect(photoTilesOf(page)).toHaveCount(2);
	expect(orders).toEqual([]);

	// «Принять» again takes what is shown.
	await page.unroute(refused);
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	const id = await acceptedNumber(page);
	const photos = (await (await request.get(`/api/v1/orders/${id}/attachments`)).json()) as {
		name: string;
	}[];
	expect(photos.map((p) => p.name.replace(/\..*$/, '')).sort()).toEqual(['keep', 'stays']);
});

test('N right after «Принять» opens the next intake, though suggestions were open in the sheet', async ({
	page
}) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	// Filled without a click: the suggestions of the three fields stay open.
	await fillDevice(page);
	await malfunctionOf(page).fill(uniq('Разбит экран'));
	// N at the very moment «Принят № …» appears: the sheet is closed, its content not yet gone.
	await page.evaluate(() => {
		const observer = new MutationObserver(() => {
			if (!/Принят № \d+/.test(document.body.textContent ?? '')) return;
			observer.disconnect();
			const target = document.activeElement ?? document.body;
			target.dispatchEvent(new KeyboardEvent('keydown', { key: 'n', code: 'KeyN', bubbles: true }));
		});
		observer.observe(document.body, { childList: true, subtree: true, characterData: true });
	});
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	await acceptedNumber(page);
	await expect(sheetOf(page)).toBeVisible();
	await expect(malfunctionOf(page)).toHaveValue('');
});

test('the form cannot be changed while «Принять» waits for its photos: the order has what was sent', async ({
	page,
	request
}) => {
	const marker = uniq('Разбит экран');
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, marker);
	let release: () => void = () => {};
	const gate = new Promise<void>((resolve) => (release = resolve));
	await page.route('**/api/v1/intake-drafts/*/attachments?*', async (route) => {
		if (route.request().method() !== 'POST') return route.fallback();
		await gate;
		await route.fallback();
	});
	await photoZoneOf(page)
		.locator('input[type=file]')
		.setInputFiles([png('slow.png', 5)]);
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	await expect(sheetOf(page).getByText('Загружаю фото…')).toBeVisible();
	// What is typed now would not be in the order: the field does not take it.
	await malfunctionOf(page).click({ force: true });
	await page.keyboard.type('xyz');
	await expect(malfunctionOf(page)).toHaveValue(marker);
	release();
	const id = await acceptedNumber(page);
	expect((await fetchOrder(request, id)).malfunction).toBe(marker);
});

test('cancel removes draft photos', async ({ page, request }) => {
	await openIntake(page);
	await photoZoneOf(page)
		.locator('input[type=file]')
		.setInputFiles([png('b.png', 2)]);
	await expect(photoTilesOf(page)).toHaveCount(1);
	const key = await page.evaluate(
		() =>
			(JSON.parse(localStorage.getItem('mw.intake.draft') ?? '{}') as { key?: string }).key ?? ''
	);
	expect(key).not.toBe('');
	const onServer = async () =>
		((await (await request.get(`/api/v1/intake-drafts/${key}/attachments`)).json()) as unknown[])
			.length;
	expect(await onServer()).toBe(1);
	// Esc and N: the photos wait with the draft.
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();
	await openIntake(page);
	await expect(photoTilesOf(page)).toHaveCount(1);

	await sheetOf(page).getByRole('button', { name: 'Отмена' }).click();
	await expect(sheetOf(page)).toBeHidden();
	await expect.poll(onServer).toBe(0);
	await openIntake(page);
	await expect(photoTilesOf(page)).toHaveCount(0);
});

test('a picture pasted into the intake over an order card goes to the intake, not to the card', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('M') });
	await page.goto(`/orders/${order.id}`);
	await expect(page.getByRole('heading', { name: `№ ${order.id}`, level: 1 })).toBeVisible();
	await expect(page.getByRole('group', { name: 'Область для фото' })).toBeVisible();
	await openIntake(page);
	await pastePicture(page, 11);
	await expect(photoTilesOf(page)).toHaveCount(1);
	const onCard = (await (
		await request.get(`/api/v1/orders/${order.id}/attachments`)
	).json()) as unknown[];
	expect(onCard).toHaveLength(0);
});

test('«Снять телефоном» объясняет, почему телефон не подключится к локальному адресу', async ({
	page
}) => {
	await openIntake(page);
	await sheetOf(page).getByRole('button', { name: 'Снять телефоном' }).click();
	const hint = page.getByRole('dialog', { name: 'Снять телефоном' });
	await expect(hint).toContainText('по адресу HTTPS или по частному IP-адресу в локальной сети');
	await expect(hint).toContainText('Текущий адрес не подходит для телефона');
	await expect(hint.getByRole('img', { name: 'QR-код для съёмки' })).toHaveCount(0);
	await hint.getByRole('button', { name: 'Готово' }).click();
	await expect(hint).toBeHidden();
	await expect(sheetOf(page)).toBeVisible();
});

test('the found clients go as soon as the phone is changed', async ({ page, request }) => {
	const phone = uniqPhone();
	await createOrder(request, { phone, model: uniq('M') });
	await openIntake(page);
	await phoneOf(page).fill(phone);
	const found = page.getByRole('option').filter({ hasText: phone.slice(-2) });
	await expect(found).toBeVisible();
	// The lookup of the new number does not answer: the cards of the old one must not stay meanwhile.
	await page.route(
		(url) => url.pathname === '/api/v1/clients/suggestions',
		() => {}
	);
	await phoneOf(page).fill(uniqPhone());
	await expect(found).toHaveCount(0);
	await expect(nameOf(page)).toBeVisible();
	await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('«Этот IMEI уже был» marks a past order under warranty', async ({ page, request }) => {
	const serial = uniq('IMEI');
	const past = await createOrder(request, {
		serial,
		master: 'Тестов',
		warranty: '30 дней',
		model: uniq('M')
	});
	const filled = await patchOrder(request, past.id, {
		work_done: 'Замена разъёма',
		final_price: 100000
	});
	await issueOnCredit(request, filled);

	await openIntake(page);
	await sheetOf(page).getByRole('textbox', { name: 'IMEI или серийный номер' }).fill(serial);
	const seen = summaryOf(page).getByRole('list', { name: 'Этот IMEI уже был' });
	await expect(seen).toContainText(`№ ${past.id}`);
	await expect(seen).toContainText(/на гарантии до \d{2}\.\d{2}\.\d{4}/);
	// При поиске нового клиента личные сведения чужого обращения скрыты.
	await seen.getByRole('button', { name: new RegExp(`№ ${past.id}(?!\\d)`) }).click();
	const history = page.getByRole('dialog', { name: 'История устройства' });
	await expect(history).toContainText('Другой клиент');
	await expect(history).not.toContainText('Замена разъёма');
	await history.getByRole('button', { name: 'Выбрать это устройство' }).click();
	await expect(sheetOf(page).getByRole('combobox', { name: /^Модель/ })).toHaveValue(past.model);
});

test('typing right after opening keeps the caret in WebKit', async ({ page }) => {
	await page.keyboard.press('n');
	await expect(sheetOf(page)).toBeVisible();
	await page.keyboard.type('8921');
	await expect(phoneOf(page)).toHaveValue('8921');
});

const draftKey = (page: Page) =>
	page.evaluate(
		() =>
			(JSON.parse(localStorage.getItem('mw.intake.draft') ?? '{}') as { key?: string }).key ?? ''
	);
const photosOnServer = async (request: APIRequestContext, key: string) =>
	((await (await request.get(`/api/v1/intake-drafts/${key}/attachments`)).json()) as unknown[])
		.length;

test('приём другого клиента не удаляет снимки отправляемого заказа', async ({ page, request }) => {
	const name = `Клиентова ${uniq('k')}`;
	await createClient(request, { full_name: name });
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, uniq('Разбит экран'));
	await photoZoneOf(page)
		.locator('input[type=file]')
		.setInputFiles([png('pending.png', 32)]);
	await expect(photoTilesOf(page)).toHaveCount(1);
	const key = await draftKey(page);
	const draft = await request.get(`/api/v1/intake-drafts/${key}/attachments`);
	expect(draft.ok()).toBe(true);
	const [uploaded] = await draft.json();
	expect(uploaded).toMatchObject({ name: 'pending.jpg', kind: 'photo', missing: false });
	const held = await holdOrders(page);
	try {
		await acceptOrderOf(page).click();
		await expect.poll(held.posts).toBe(1);
		await page.keyboard.press('Escape');
		await expect(sheetOf(page)).toBeHidden();
		await page.keyboard.press(`${await mod(page)}+KeyF`);
		const palette = page.getByRole('dialog', { name: 'Найти или выполнить' });
		await palette.getByRole('combobox').fill(name);
		await palette.getByRole('option', { name: new RegExp(`^${name}`) }).click();
		await page.getByRole('dialog', { name }).getByRole('button', { name: 'Новый заказ' }).click();
		await expect(sheetOf(page).getByRole('region', { name: 'Клиент заказа' })).toContainText(name);
		await expect(malfunctionOf(page)).toHaveValue('');
	} finally {
		held.letGo();
	}
	const { id } = await (await held.answered).json();
	const photos = await request.get(`/api/v1/orders/${id}/attachments`);
	expect(photos.ok()).toBe(true);
	expect(await photos.json()).toMatchObject([
		{ id: uploaded.id, order_id: id, name: 'pending.jpg', kind: 'photo', missing: false }
	]);
});

test("a draft replaced by another client's intake loses its photos at once, after a reload too", async ({
	page,
	request
}) => {
	await openIntake(page);
	await photoZoneOf(page)
		.locator('input[type=file]')
		.setInputFiles([png('old.png', 31)]);
	await expect(photoTilesOf(page)).toHaveCount(1);
	const key = await draftKey(page);
	expect(key).not.toBe('');
	expect(await photosOnServer(request, key)).toBe(1);
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();

	// The page is loaded again (the draft waits in the storage), then the intake of another client.
	const name = `Клиентова ${uniq('k')}`;
	const c = await createClient(request, { full_name: name });
	await page.goto(`/clients?client=${c.id}`);
	await page.getByRole('dialog', { name }).getByRole('button', { name: 'Новый заказ' }).click();
	await expect(sheetOf(page)).toBeVisible();
	await expect(photoTilesOf(page)).toHaveCount(0);
	await expect.poll(() => photosOnServer(request, key)).toBe(0);
});

test('«Повторить» of a failed upload keeps the limit of ten photos', async ({ page, request }) => {
	await openIntake(page);
	let fail = true;
	let posts = 0;
	await page.route('**/api/v1/intake-drafts/*/attachments?*', async (route) => {
		if (route.request().method() !== 'POST') return route.fallback();
		posts += 1;
		if (fail) return route.abort('failed');
		await route.fallback();
	});
	await photoZoneOf(page)
		.locator('input[type=file]')
		.setInputFiles([png('late.png', 40)]);
	const toast = toastsOf(page).filter({ hasText: 'late.png' });
	await expect(toast).toContainText('нет связи с сервером');
	// The ten places are filled meanwhile.
	fail = false;
	await photoZoneOf(page)
		.locator('input[type=file]')
		.setInputFiles(Array.from({ length: 10 }, (_, i) => png(`p${i}.png`, 50 + i)));
	await expect(photoTilesOf(page)).toHaveCount(10);
	const before = posts;
	await toast.getByRole('button', { name: 'Повторить' }).click();
	await expect(
		toastsOf(page).getByText('При приёме можно добавить не больше 10 фото')
	).toBeVisible();
	await page.waitForTimeout(200);
	expect(posts).toBe(before);
	await expect(photoTilesOf(page)).toHaveCount(10);
	expect(await photosOnServer(request, await draftKey(page))).toBe(10);
});

test('две вкладки принимают разные неисправности из одного черновика', async ({
	page,
	context,
	request
}) => {
	const one = uniq('Сломан экран');
	const two = uniq('Не заряжается');
	const client = await createClient(request, { full_name: `Клиентова ${uniq('k')}` });
	await openIntake(page);
	await nameOf(page).fill(client.full_name);
	await page.getByRole('option').filter({ hasText: client.full_name }).click();
	await fillByHand(page, one);
	const stored = () =>
		page.evaluate(() => JSON.parse(localStorage.getItem('mw.intake.draft') ?? '{}').malfunction);
	await expect.poll(stored).toBe(one);
	const other = await context.newPage();
	await openOrders(other);
	await other.keyboard.press('n');
	await expect(malfunctionOf(other)).toHaveValue(one);
	await malfunctionOf(other).fill(two);
	await expect.poll(stored).toBe(two);
	await acceptOrderOf(page).click();
	const first = await acceptedNumber(page);
	await expect(sheetOf(other)).toContainText('Ваши правки остались здесь');
	await acceptOrderOf(other).click();
	const second = await acceptedNumber(other);
	expect(second).not.toBe(first);
	expect((await fetchOrder(request, first)).malfunction).toBe(one);
	expect((await fetchOrder(request, second)).malfunction).toBe(two);
});

test('an order the server already had says «уже был принят», not «Принят»', async ({ page }) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, uniq('Разбит экран'));
	// The answer of an earlier attempt: the same order, marked as a replay.
	await page.route('**/api/v1/orders', async (route) => {
		if (route.request().method() !== 'POST') return route.fallback();
		const response = await route.fetch();
		await route.fulfill({ response, headers: { ...response.headers(), 'x-mw-replayed': '1' } });
	});
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	await expect(toastsOf(page).getByText(/^Заказ № \d+ уже был принят$/)).toBeVisible();
	await expect(toastsOf(page).getByText(/^Принят № \d+$/)).toHaveCount(0);
	await expect(sheetOf(page)).toBeHidden();
});

test('the master is chosen from the masters and is the same in the accepted order', async ({
	page,
	request
}) => {
	const master = uniq('Мастер');
	await masterId(request, master);
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await nameOf(page).fill(`Тестов ${uniq('П')}`);
	await fillDevice(page);
	await malfunctionOf(page).fill('Не заряжается');
	await sheetOf(page).getByRole('combobox', { name: 'Мастер' }).click();
	await page.getByRole('option', { name: master, exact: true }).click();
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeHidden();
	const id = await acceptedNumber(page);
	expect((await fetchOrder(request, id)).master).toBe(master);
	await toastsOf(page).getByRole('button', { name: 'Открыть' }).click();
	await expect(panelOf(page, id).getByRole('combobox', { name: 'Мастер' })).toContainText(master);
});

test('a pattern key from intake is kept on the order', async ({ page, request }) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await nameOf(page).fill(`Тестов ${uniq('П')}`);
	await fillDevice(page);
	await malfunctionOf(page).fill('Не заряжается');
	const field = sheetOf(page).getByRole('button', { name: 'Графический ключ', exact: true });
	await expect(field).toHaveText('Не задан');
	await field.click();
	const popover = page.getByRole('dialog', { name: 'Графический ключ', exact: true });
	for (const n of [1, 5, 9, 6])
		await popover.getByRole('button', { name: `Точка ${n}`, exact: true }).click();
	await expect(popover).toContainText('1 · 5 · 9 · 6');
	await expect(popover).toContainText('Ключ готов');
	// Пока ключ не подтверждён, «Ещё устройство» не должно отправить заказ без него.
	await page.keyboard.press(`${await mod(page)}+Shift+Enter`);
	await expect(popover).toContainText('1 · 5 · 9 · 6');
	await popover.getByRole('button', { name: 'Готово' }).click();
	await expect(popover).toBeHidden();
	// The popover closed, the sheet stayed.
	await expect(field).toHaveText('Задан, 4 точки');
	await field.click();
	await popover.getByRole('button', { name: 'Сбросить' }).click();
	await popover.getByRole('button', { name: 'Отмена', exact: true }).click();
	await expect(popover).toBeHidden();
	await expect(field).toHaveText('Задан, 4 точки');
	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	await expect(sheetOf(page)).toBeHidden();
	const id = await acceptedNumber(page);
	expect((await fetchOrder(request, id)).device_pattern).toBe('1596');

	await toastsOf(page).getByRole('button', { name: 'Открыть' }).click();
	const panel = panelOf(page, id);
	await panel.getByRole('button', { name: 'Сведения об устройстве' }).click();
	await expect(panel.getByText('Ключ ••••')).toBeVisible();
	await expect(panel.getByText('1 · 5 · 9 · 6')).toHaveCount(0);
	await panel.getByRole('button', { name: 'Показать ключ' }).click();
	await expect(panel.getByText('Ключ 1 · 5 · 9 · 6')).toBeVisible();
});

test('удержание Ctrl/⌘+Enter в окне ключа не отправляет заполненный заказ', async ({
	page,
	request
}) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	const marker = uniq('Проверка кнопки');
	await fillByHand(page, marker);
	const field = sheetOf(page).getByRole('button', { name: 'Графический ключ', exact: true });
	await field.click();
	const grid = page.getByRole('dialog', { name: 'Графический ключ', exact: true });
	for (const n of [1, 5, 9, 6])
		await grid.getByRole('button', { name: 'Точка ' + n, exact: true }).click();
	const key = await mod(page);
	await page.keyboard.down(key);
	await page.keyboard.down('Enter');
	await expect(grid).toBeHidden();
	await expect(field).toBeFocused();
	await page.keyboard.down('Enter');
	await page.keyboard.up('Enter');
	await page.keyboard.up(key);
	await expect(field).toHaveText('Задан, 4 точки');
	await expect(acceptOrderOf(page)).toBeEnabled();
	expect(await ordersWith(request, marker)).toBe(0);
	await expect(sheetOf(page)).toBeVisible();
});

test('ключ 5×5 восстанавливается из черновика и меняется на 4×4 в панели заказа', async ({
	page,
	request
}) => {
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await fillByHand(page, uniq('Проверка экрана'));
	const field = sheetOf(page).getByRole('button', { name: 'Графический ключ', exact: true });
	const grid = page.getByRole('dialog', { name: 'Графический ключ', exact: true });
	const point = (n: number) => grid.getByRole('button', { name: 'Точка ' + n, exact: true });
	await field.click();
	await grid.getByRole('radio', { name: '5×5' }).check();
	await point(1).dragTo(point(25));
	await expect(grid).toContainText('1 · 7 · 13 · 19 · 25');
	await grid.getByRole('button', { name: 'Готово' }).click();
	await expect(field).toContainText('5×5');
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();
	await openIntake(page);
	await field.click();
	await expect(grid.getByRole('radio', { name: '5×5' })).toBeChecked();
	await expect(point(25)).toHaveText('5');
	await grid.getByRole('button', { name: 'Отмена', exact: true }).click();
	await acceptOrderOf(page).click();
	const id = await acceptedNumber(page);
	expect((await fetchOrder(request, id)).device_pattern).toBe('5:1,7,13,19,25');
	await toastsOf(page).getByRole('button', { name: 'Открыть' }).click();
	const panel = panelOf(page, id);
	await panel.getByRole('button', { name: 'Сведения об устройстве' }).click();
	await expect(panel.getByText('Ключ ••••')).toBeVisible();
	await panel.getByRole('button', { name: 'Показать ключ' }).click();
	await expect(panel).toContainText('5×5 · 1 · 7 · 13 · 19 · 25');
	await panel.getByRole('button', { name: 'Изменить пароль…' }).click();
	const edit = page.getByRole('dialog', { name: 'Пароль устройства', exact: true });
	await edit.getByRole('button', { name: 'Графический ключ', exact: true }).click();
	await grid.getByRole('radio', { name: '4×4' }).check();
	await point(1).press('Space');
	await point(16).press('Enter');
	await grid.getByRole('button', { name: 'Готово' }).click();
	await edit.getByRole('button', { name: /^Сохранить/ }).click();
	await expect.poll(async () => (await fetchOrder(request, id)).device_pattern).toBe('4:1,6,11,16');
});

test.describe('Приём на телефоне', () => {
	test.use({ viewport: { width: 360, height: 640 }, hasTouch: true });
	for (const [width, scale] of [
		[320, 1.5],
		[360, 1.5],
		[600, 1],
		[810, 0.9],
		[900, 1]
	] as const) {
		test(`кнопка номера оставляет весь телефон видимым при ширине ${width} и масштабе ${scale}`, async ({
			page
		}) => {
			await page.setViewportSize({ width, height: 720 });
			await page.evaluate(
				(scale) => localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale })),
				scale
			);
			await openOrders(page);
			await openIntake(page);
			const phone = phoneOf(page);
			await phone.fill('79000000000');
			await nameOf(page).focus();
			await expect(sheetOf(page).getByRole('button', { name: /\+7/ })).toBeVisible();
			await expect(phone).toHaveValue('900 000-00-00');
			const extra = sheetOf(page).getByRole('button', { name: '＋ номер' });
			await expect(extra).toBeVisible();
			expect
				.soft(await phone.evaluate((el) => el.scrollWidth - el.clientWidth))
				.toBeLessThanOrEqual(1);
			await extra.tap();
			await expect(sheetOf(page).getByRole('textbox', { name: 'Номер 2' })).toBeFocused();
		});
	}

	test('масштаб 150 % оставляет место для исходного имени и кнопок приёма', async ({ page }) => {
		await page.setViewportSize({ width: 320, height: 720 });
		await page.evaluate(() =>
			localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
		);
		await openOrders(page);
		await openIntake(page);
		const sheet = sheetOf(page);
		const directory = sheet.getByRole('button', { name: 'Выбрать из справочника' });
		await expect(directory).toHaveText('Выбрать');
		const cancel = await sheet.getByRole('button', { name: 'Отмена', exact: true }).boundingBox();
		const next = await sheet.getByRole('button', { name: 'Ещё устройство' }).boundingBox();
		expect.soft(cancel!.y).toBeCloseTo(next!.y, 0);
		await nameOf(page).fill('пРИМЕР пЁТр ');
		const original = sheet.getByText('Было «пРИМЕР пЁТр »');
		await expect(original).toBeVisible();
		const lines = await original.evaluate((el) => {
			const word = 'пРИМЕР';
			const index = el.textContent!.indexOf(word);
			const range = new Range();
			range.setStart(el.firstChild!, index);
			range.setEnd(el.firstChild!, index + word.length);
			return range.getClientRects().length;
		});
		expect.soft(lines).toBe(1);
		await sheet.getByRole('button', { name: 'Отменить', exact: true }).tap();
		await expect(nameOf(page)).toHaveValue('пРИМЕР пЁТр ');
	});

	test('узкий экран вмещает ключ 5×5 и меню приёма', async ({ page }) => {
		await openIntake(page);
		const sheet = sheetOf(page);
		await sheet.getByRole('button', { name: 'Графический ключ', exact: true }).click();
		const grid = page.getByRole('dialog', { name: 'Графический ключ', exact: true });
		await grid.getByRole('radio', { name: '5×5' }).check();
		await expect(grid.getByRole('button', { name: 'Отмена', exact: true })).toBeInViewport({
			ratio: 0.99
		});
		await expect(grid.getByRole('button', { name: 'Готово' })).toBeInViewport({ ratio: 0.99 });
		for (const n of [5, 21]) {
			const point = grid.getByRole('button', { name: 'Точка ' + n, exact: true });
			await expect(point).toBeInViewport({ ratio: 0.99 });
			await point.tap();
		}
		await expect(grid).toContainText('5 · 9 · 13 · 17 · 21');
		await grid.getByRole('button', { name: 'Готово' }).click();
		const cancel = sheet.getByRole('button', { name: 'Отмена', exact: true });
		const accept = acceptOrderOf(page);
		await expect(cancel).toBeVisible();
		await expect
			.poll(async () => Math.abs((await cancel.boundingBox())!.y - (await accept.boundingBox())!.y))
			.toBeLessThan(1);
		await expect(sheet.getByRole('button', { name: 'Варианты приёма' })).toBeInViewport({
			ratio: 0.99
		});
		await sheet.getByRole('button', { name: 'Варианты приёма' }).click();
		await expect(page.getByRole('menuitem', { name: 'Без печати' })).toBeInViewport({
			ratio: 0.99
		});
	});
});

test('completeness is picked from a list, the most used first', async ({ page, request }) => {
	const mark = uniq('К');
	const [rare, common, own] = [`Реже ${mark}`, `Чаще ${mark}`, `Своё ${mark}`];
	// The rare one is earlier in the dictionary: only the counts put the common one first.
	await addDictionaryItem(request, 'completeness', rare);
	await addDictionaryItem(request, 'completeness', common);
	for (let i = 0; i < 3; i++) await createOrder(request, { completeness: common });
	await createOrder(request, { completeness: rare });

	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await nameOf(page).fill(`Тестов ${uniq('П')}`);
	await fillDevice(page);
	await malfunctionOf(page).fill('Не заряжается');
	await completenessOf(page).click();
	await completenessOf(page).fill(mark);
	const options = page.getByRole('option').filter({ hasText: mark });
	await expect(options).toHaveText([common, rare, `Добавить «${mark}»`]);
	await options.first().click();
	await expect(tagOf(page, common)).toBeVisible();
	// The chosen value is not offered again.
	await completenessOf(page).fill(mark);
	await expect(options).toHaveText([rare, `Добавить «${mark}»`]);
	await completenessOf(page).fill(own);
	await page.keyboard.press('Enter');
	await expect(tagOf(page, own)).toBeVisible();

	await sheetOf(page)
		.getByRole('button', { name: /^Принять/ })
		.click();
	await expect(sheetOf(page)).toBeHidden();
	const id = await acceptedNumber(page);
	expect((await fetchOrder(request, id)).completeness).toBe(`${common}, ${own}`);
});

test('text typed in «Комплектность» and not added stops «Принять» until Enter adds it', async ({
	page,
	request
}) => {
	const value = uniq('Зарядка');
	const hint = 'Нажмите Enter, чтобы добавить, или очистите поле';
	await openIntake(page);
	await phoneOf(page).fill(uniqPhone());
	await nameOf(page).fill(`Тестов ${uniq('П')}`);
	await fillDevice(page);
	await malfunctionOf(page).fill('Не заряжается');
	await completenessOf(page).click();
	await completenessOf(page).fill(value);
	const accept = sheetOf(page).getByRole('button', { name: /^Принять/ });
	await accept.click();
	// Not added, not lost: the sheet stays and the field says what to do.
	await expect(completenessOf(page)).toBeFocused();
	await expect(completenessOf(page)).toHaveAccessibleDescription(hint);
	await expect(completenessOf(page)).toHaveValue(value);
	await expect(tagOf(page, value)).toHaveCount(0);
	// Ctrl/⌘+Enter is stopped the same way.
	await page.keyboard.press(`${await mod(page)}+Enter`);
	await expect(sheetOf(page)).toBeVisible();
	await expect(completenessOf(page)).toHaveAccessibleDescription(hint);
	await expect(tagOf(page, value)).toHaveCount(0);

	await page.keyboard.press('Enter');
	await expect(tagOf(page, value)).toBeVisible();
	await expect(completenessOf(page)).not.toHaveAccessibleDescription(hint);
	await accept.click();
	await expect(sheetOf(page)).toBeHidden();
	const id = await acceptedNumber(page);
	expect((await fetchOrder(request, id)).completeness).toContain(value);
});

test('without the usage counts the list keeps the order of the dictionary', async ({
	page,
	request
}) => {
	const mark = uniq('С');
	const [first, second] = [`Первое ${mark}`, `Второе ${mark}`];
	await addDictionaryItem(request, 'condition', first);
	await addDictionaryItem(request, 'condition', second);
	await createOrder(request, { device_condition: second });
	// A user without the right to the counts: the server refuses them.
	let refused = 0;
	await page.route('**/api/v1/dictionaries/*/usage', (route) => {
		refused += 1;
		return route.fulfill({
			status: 403,
			contentType: 'application/json',
			body: JSON.stringify({
				code: 'forbidden',
				message: 'Недостаточно прав: Настройки',
				permission: 'settings_manage',
				fields: [],
				current_version: null,
				retry_after_secs: null,
				diagnostics: []
			})
		});
	});

	await openIntake(page);
	await expect.poll(() => refused).toBeGreaterThan(0);
	await conditionOf(page).click();
	await conditionOf(page).fill(mark);
	const options = page.getByRole('option').filter({ hasText: mark });
	await expect(options).toHaveText([first, second, `Добавить «${mark}»`]);
	// Typing highlights the first option; ↓ moves to the next one.
	await expect(options.first()).toHaveAttribute('data-highlighted', '');
	await page.keyboard.press('ArrowDown');
	await expect(options.nth(1)).toHaveAttribute('data-highlighted', '');
	await page.keyboard.press('Enter');
	await expect(tagOf(page, second)).toBeVisible();
	await page.keyboard.press('Backspace');
	await expect(tagOf(page, second)).toHaveCount(0);
	await expect(sheetOf(page)).toBeVisible();
});

test('the lists do not wait for the usage counts; the most used go up when the counts come', async ({
	page,
	request
}) => {
	const mark = uniq('С');
	const [first, second] = [`Первое ${mark}`, `Второе ${mark}`];
	const type = `Тип ${mark}`;
	await addDictionaryItem(request, 'device_type', type);
	await addDictionaryItem(request, 'condition', first);
	await addDictionaryItem(request, 'condition', second);
	await createOrder(request, { device_condition: second });
	// The counts are slow: held until the test lets them go.
	let slow = true;
	const held: Route[] = [];
	await page.route('**/api/v1/dictionaries/*/usage', (route) =>
		slow ? void held.push(route) : route.continue()
	);

	await openIntake(page);
	await expect.poll(() => held.length).toBeGreaterThan(0);
	await typeOf(page).fill(mark);
	await expect(page.getByRole('option', { name: type, exact: true })).toBeVisible();
	await typeOf(page).fill('');
	await conditionOf(page).click();
	await conditionOf(page).fill(mark);
	const options = page.getByRole('option').filter({ hasText: mark });
	await expect(options).toHaveText([first, second, `Добавить «${mark}»`]);

	slow = false;
	for (const route of held.splice(0)) await route.continue();
	await expect(options).toHaveText([second, first, `Добавить «${mark}»`]);
});

test('выбор из справочника по адресу и приём запчасти клиента', async ({ page, request }) => {
	const address = uniq('Переулок');
	const c = await createClient(request, { address });
	await openIntake(page);
	const sheet = sheetOf(page);
	await sheet.getByRole('button', { name: 'Выбрать из справочника' }).click();
	const directory = page.getByRole('dialog', { name: 'Выбор клиента' });
	await directory.getByRole('searchbox').fill(address);
	await directory.getByRole('button', { name: new RegExp(c.full_name) }).click();
	await expect(directory).toBeHidden();
	await expect(sheet).toContainText(address);
	await fillByHand(page, uniq('Причина'));
	const checkbox = sheet.getByRole('checkbox', { name: 'Запчасть предоставил клиент' });
	const picker = sheet.getByRole('combobox', { name: 'Запчасть клиента' });
	await expect(picker).toHaveCount(0);
	await checkbox.check();
	await picker.click();
	await page.getByRole('option', { name: 'Дисплей', exact: true }).click();
	await acceptOrderOf(page).click();
	const id = await acceptedNumber(page);
	const order = await fetchOrder(request, id);
	expect(order.client_id).toBe(c.id);
	expect(order.client_part).toBe('Дисплей');
	await toastsOf(page).getByRole('button', { name: 'Открыть' }).click();
	await expect(panelOf(page, id)).toContainText('Запчасть предоставил клиент');
	await expect(panelOf(page, id)).toContainText('Дисплей');
});

test('после потери ответа можно уточнить чек-лист без загрузки новых фото и без дубля заказа', async ({
	page,
	request
}) => {
	const marker = uniq('Проверка');
	const late = await acceptWithoutAnswer(page, request, marker);
	try {
		const sheet = sheetOf(page);
		const start = sheet.getByRole('button', { name: 'Чек-лист', exact: true });
		await expect(start).toBeEnabled();
		await start.click();
		const check = page.getByRole('dialog', { name: 'Чек-лист устройства' });
		await check.getByRole('button', { name: 'Исправно', exact: true }).first().click();
		await check.getByRole('button', { name: /Фото дефектов/ }).click();
		await expect(check.getByRole('button', { name: 'Загрузить фото' })).toHaveCount(0);
		await check.getByRole('button', { name: 'Сохранить', exact: true }).click();
		await expect(check).toBeHidden();
		await page.keyboard.press(`${await mod(page)}+Enter`);
		await expect(acceptedNote(page)).toBeVisible();
		expect(await ordersWith(request, marker)).toBe(1);
	} finally {
		late.letGo();
	}
});

test('черновик только с фото нельзя использовать при новом приёме из истории', async ({
	page,
	request
}) => {
	const next = await createOrder(request, { model: uniq('Другой аппарат') });
	await openOrders(page);
	await openIntake(page);
	await photoZoneOf(page).locator('input[type=file]').setInputFiles(png('other.png', 104));
	await expect(photoTilesOf(page)).toHaveCount(1);
	await page.keyboard.press('Escape');
	await expect(sheetOf(page)).toBeHidden();
	await page.goto(`/orders/${next.id}`);
	await page.getByRole('main').getByRole('button', { name: 'История устройства' }).click();
	await page
		.getByRole('dialog', { name: 'История устройства' })
		.getByRole('button', { name: 'Принять повторно' })
		.click();
	const form = sheetOf(page);
	await expect(photoTilesOf(page)).toHaveCount(1);
	await expect(form).toContainText('незавершённый приём');
	await expect(form.getByRole('combobox', { name: /^Модель/ })).toHaveValue('');
	await expect(form.getByRole('button', { name: 'Снять привязку' })).toHaveCount(0);
	await form.getByRole('button', { name: 'Отмена', exact: true }).click();
	await expect(form).toBeHidden();
	await page.getByRole('main').getByRole('button', { name: 'История устройства' }).click();
	await page
		.getByRole('dialog', { name: 'История устройства' })
		.getByRole('button', { name: 'Принять повторно' })
		.click();
	await expect(form.getByRole('combobox', { name: /^Модель/ })).toHaveValue(next.model);
	await expect(photoTilesOf(page)).toHaveCount(0);
});
