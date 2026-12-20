import { expect, test, type Page } from '@playwright/test';
import {
	createOrder,
	fetchOrder,
	issueOnCredit,
	warrantyIntake,
	patchOrder,
	statusId,
	tinyPng,
	uniq,
	uniqPhone
} from './support/api';

const wizard = (page: Page) => page.getByRole('dialog', { name: 'Чек-лист устройства' });
const inspect = (page: Page) => page.getByRole('button', { name: 'Чек-лист', exact: true }).click();
const save = (page: Page) =>
	wizard(page).getByRole('button', { name: 'Сохранить', exact: true }).click();
const item = (page: Page, name: string) => wizard(page).getByRole('group', { name, exact: true });
const progress = (page: Page) => wizard(page).getByRole('status', { name: 'Сводка проверок' });
const skipDialog = (page: Page) => page.getByRole('dialog', { name: 'Причина пропуска' });

test('«Назад» из карточки сохраняет отметки при отмене выхода из осмотра', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { model: uniq('Ноутбук'), device_type: 'Ноутбук' });
	await page.goto('/orders?client=' + order.client_id);
	await page
		.getByRole('row')
		.filter({ has: page.getByRole('gridcell', { name: String(order.id), exact: true }) })
		.getByRole('gridcell')
		.nth(3)
		.click();
	await page.getByRole('button', { name: 'Открыть карточку' }).click();
	await expect(page).toHaveURL(new RegExp('/orders/' + order.id + '$'));
	const address = page.url();
	await inspect(page);
	const checked = item(page, 'Включение').getByRole('button', { name: 'Исправно' });
	await checked.click();
	await page.goBack();
	await page
		.getByRole('alertdialog', { name: 'Оставить изменения без сохранения?' })
		.getByRole('button', { name: 'Отмена' })
		.click();
	await expect(page).toHaveURL(address);
	await expect(checked).toHaveAttribute('aria-pressed', 'true');
});

test('при повторном приёме выдача начинается по новому набору и не получает старые ответы', async ({
	page,
	request
}) => {
	const old = {
		template: {
			id: 'screen',
			name: 'Осмотр',
			items: [{ key: 'screen', label: 'Экран', group: 'Корпус', icon: 'display' }]
		},
		results: [{ key: 'screen', status: 'defect' as const, note: 'Полоса' }],
		photos: [],
		note: 'Первое обращение'
	};
	const o = await createOrder(request, {
		model: uniq('Сервис'),
		master: uniq('Мастер'),
		status_id: await statusId(request, 'Готов'),
		checklist: old
	});
	const issued = await issueOnCredit(
		request,
		await patchOrder(request, o.id, {
			outgoing_checklist: old,
			work_done: 'Замена платы',
			final_price: 120000
		})
	);
	const child = await warrantyIntake(
		request,
		issued.id,
		'Повторное обращение',
		issued.issued_at!.slice(0, 10) + 'T00:00:00'
	);
	expect(child.checklist).toBeNull();
	expect(child.outgoing_checklist).toBeNull();
	const current = await patchOrder(request, child.id, {
		checklist: {
			template: {
				id: 'ports',
				name: 'Повторный осмотр',
				items: [{ key: 'hdmi', icon: 'hdmi', group: 'Разъёмы', label: 'HDMI' }]
			},
			results: [{ key: 'hdmi', status: 'defect', note: 'Нет сигнала' }],
			note: 'Повторный приём',
			photos: []
		}
	});
	await page.goto('/orders/' + child.id);
	await inspect(page);
	const dialog = wizard(page);
	await expect(item(page, 'HDMI')).toBeVisible();
	await dialog.getByRole('button', { name: 'Выдача', exact: true }).click();
	await expect(item(page, 'Экран')).toHaveCount(0);
	await expect(item(page, 'HDMI').getByText(/При приёме.*Нет сигнала/)).toBeVisible();
	await item(page, 'HDMI').getByRole('button', { name: 'Исправно' }).click();
	await save(page);
	await expect(dialog).toBeHidden();
	const updated = await fetchOrder(request, child.id);
	expect((await fetchOrder(request, o.id)).outgoing_checklist).toEqual(issued.outgoing_checklist);
	expect(updated.checklist).toEqual(current.checklist);
	expect(updated.outgoing_checklist?.results).toEqual([{ key: 'hdmi', status: 'ok', note: '' }]);
	expect(updated.outgoing_checklist_stamp?.at).toBeTruthy();
});

test('перед выгрузкой PDF показывает добавленные на другом месте фото и запрашивает повторный выбор', async ({
	page,
	request
}) => {
	const o = await createOrder(request, {
		model: uniq('Осмотр'),
		checklist: {
			template: {
				id: 'a',
				name: 'Проверка',
				items: [{ key: 'hdmi', icon: 'hdmi', group: 'Разъёмы', label: 'HDMI' }]
			},
			results: [],
			note: '',
			photos: []
		}
	});
	await page.goto('/orders/' + o.id);
	await inspect(page);
	await wizard(page).getByRole('button', { name: 'Печать и PDF' }).click();
	const preview = page.getByRole('dialog', { name: /Чек-лист при приёме/ });
	await expect(preview.getByRole('img')).toHaveCount(1);
	const uploaded = await request.post('/api/v1/orders/' + o.id + '/attachments?name=detail.png', {
		headers: { 'Content-Type': 'application/octet-stream' },
		data: tinyPng(320)
	});
	await expect(uploaded).toBeOK();
	const photo = await uploaded.json();
	await patchOrder(request, o.id, {
		checklist: {
			...o.checklist!,
			photos: [
				{
					attachment_id: photo.id,
					description: 'Скол',
					x: 0,
					y: 0,
					width: 1,
					height: 1
				}
			]
		}
	});
	const pdf = preview.getByRole('button', { name: 'Сохранить PDF' });
	await pdf.click();
	await preview.getByRole('button', { name: 'Обновить предпросмотр' }).click();
	await expect(preview.getByRole('img')).toHaveCount(2);
	await preview.getByRole('checkbox', { name: 'Страница 2' }).uncheck();
	const download = page.waitForEvent('download');
	await pdf.click();
	expect((await download).suggestedFilename()).toMatch(/\.pdf$/);
});
test('приём с дефектом, фото с кадрированием и отдельная проверка перед выдачей', async ({
	page,
	request
}) => {
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	await intake.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	await intake.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Приёмка'));
	await intake.getByRole('combobox', { name: /^Тип устройства/ }).fill('Телефон');
	await intake.getByRole('combobox', { name: /^Бренд/ }).fill('Тест');
	await intake.getByRole('combobox', { name: /^Модель/ }).fill('Тест 15');
	await intake.getByRole('textbox', { name: /^Неисправность/ }).fill('Заменить стекло');
	await inspect(page);
	const dialog = wizard(page);
	const glass = item(page, 'Стекло экрана');
	await glass.getByRole('button', { name: 'Дефект' }).click();
	await glass.getByRole('textbox').fill('Скол в углу');
	await dialog.getByRole('button', { name: /Фото дефектов/ }).click();
	const chooser = page.waitForEvent('filechooser');
	await dialog.getByRole('button', { name: 'Загрузить фото' }).click();
	await (
		await chooser
	).setFiles({ name: 'glass.png', mimeType: 'image/png', buffer: tinyPng(1326) });
	const photo = page.getByRole('dialog', { name: 'Фото дефекта', exact: true });
	await expect(photo.getByRole('button', { name: 'Применить' })).toBeDisabled();
	await photo.getByRole('textbox', { name: 'Описание дефекта' }).fill('Скол справа');
	await photo.getByRole('slider', { name: 'Масштаб' }).press('ArrowRight');
	await photo.getByRole('button', { name: 'Применить' }).click();
	await save(page);
	await expect(dialog).toBeHidden();
	const created = page.waitForResponse(
		(r) => r.request().method() === 'POST' && r.url().endsWith('/api/v1/orders')
	);
	const options = intake.getByRole('button', { name: 'Варианты приёма' });
	await options.click();
	const checklist = page.getByRole('menuitemcheckbox', { name: 'Чек-лист' });
	await checklist.click();
	await expect(checklist).toBeChecked();
	await page.keyboard.press('Escape');
	await intake.getByRole('button', { name: 'Ещё устройство' }).click();
	const { id } = await (await created).json();
	const printed = page.getByRole('dialog', { name: 'Чек-лист при приёме · № ' + id });
	await expect(printed.getByRole('img')).toHaveCount(2);
	await page.keyboard.press('Escape');
	await expect(printed).toBeHidden();
	await options.click();
	await expect(page.getByRole('menu')).toBeVisible();
	await expect(checklist).toHaveCount(0);
	await page.keyboard.press('Escape');
	await inspect(page);
	await expect(progress(page)).toContainText('Проверено 0 из');
	await dialog.getByRole('button', { name: /Фото дефектов/ }).click();
	await expect(dialog.getByRole('button', { name: /Добавить фото/ })).toHaveCount(0);
	await page.keyboard.press('Escape');
	const order = await fetchOrder(request, id);
	expect(order.checklist?.results[0]?.note).toBe('Скол в углу');
	expect(order.checklist?.photos[0]?.width).toBeLessThan(1);
	await page.goto('/orders/' + id);
	await inspect(page);
	await dialog.getByRole('button', { name: 'Выдача', exact: true }).click();
	await expect(glass.getByText(/При приёме.*Скол в углу/)).toBeVisible();
	await glass.getByRole('button', { name: 'Исправно' }).click();
	await save(page);
	await expect(dialog).toBeHidden();
	const final = await fetchOrder(request, id);
	expect(final.checklist).toEqual(order.checklist);
	expect(final.outgoing_checklist?.results).toEqual([{ key: 'glass', status: 'ok', note: '' }]);
	await page.getByRole('button', { name: 'Печать', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Чек-лист при приёме' }).click();
	const preview = page.getByRole('dialog', { name: /Чек-лист при приёме/ });
	await expect(preview.getByRole('img')).toHaveCount(2);
	const download = page.waitForEvent('download');
	await preview.getByRole('button', { name: 'Сохранить PDF' }).click();
	expect((await download).suggestedFilename()).toMatch(/\.pdf$/);
});
test('узкий экран, частичная проверка ноутбука и один лист без фото', async ({ page, request }) => {
	const o = await createOrder(request, { device_type: 'Ноутбук', malfunction: uniq() });
	await page.setViewportSize({ width: 320, height: 640 });
	await page.goto('/orders/' + o.id);
	await inspect(page);
	const dialog = wizard(page);
	await expect(dialog.getByText('Ноутбук', { exact: true })).toBeVisible();
	const ok = item(page, 'Включение').getByRole('button', { name: 'Исправно' });
	expect(
		await ok.evaluate((el) => {
			const r = document.createRange();
			r.selectNodeContents(el);
			return r.getClientRects().length;
		})
	).toBe(1);
	await item(page, 'Включение').getByRole('button', { name: 'Дефект' }).click();
	await dialog.getByRole('button', { name: 'Разделы' }).click();
	await page.getByRole('menuitem', { name: /Разъёмы.*Без отметки/ }).click();
	await expect(item(page, 'HDMI')).toBeInViewport();
	await dialog.getByRole('button', { name: /^Пропустить \d+ провер/ }).click();
	const skip = skipDialog(page);
	await expect(skip.getByRole('listitem').filter({ hasText: 'Включение' })).toHaveCount(0);
	await expect(skip.getByRole('listitem').filter({ hasText: 'HDMI' })).toHaveCount(1);
	await skip.getByRole('radio', { name: 'Устройство не включается' }).check();
	const note = 'Причина пропуска — Устройство не включается';
	await expect(skip.getByRole('region', { name: 'Комментарий для клиента' })).toHaveText(note);
	await skip.getByRole('button', { name: 'Пропустить', exact: true }).click();
	await expect(progress(page)).toContainText('Проверено 1 из');
	await expect(progress(page)).toContainText('Без отметки 0');
	await dialog.getByRole('button', { name: /Итоги/ }).click();
	await expect(dialog.getByText('Диск и S.M.A.R.T.', { exact: true })).toBeVisible();
	expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	await save(page);
	await expect(dialog).toBeHidden();
	const saved = (await fetchOrder(request, o.id)).checklist!;
	expect(saved.results.filter((r) => r.status === 'ok')).toHaveLength(0);
	expect(saved.results.filter((r) => r.status === 'defect')).toHaveLength(1);
	expect(saved.note).toBe(note);
	expect(saved.results).toHaveLength(saved.template.items.length);
	await inspect(page);
	await dialog.getByRole('button', { name: 'Печать и PDF' }).click();
	await expect(
		page.getByRole('dialog', { name: /Чек-лист при приёме/ }).getByRole('img')
	).toHaveCount(1);
});

test('изменение заказа на другом месте не мешает сохранить осмотр, конфликт ответов требует выбора', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { device_type: 'Телефон', model: uniq('Про') });
	await page.goto('/orders/' + o.id);
	await inspect(page);
	const glass = item(page, 'Стекло экрана');
	await glass.getByRole('button', { name: 'Дефект' }).click();
	await glass.getByRole('textbox').fill('Скол');
	await patchOrder(request, o.id, { malfunction: 'Правка на другом месте' });
	await save(page);
	await expect(wizard(page)).toBeHidden();
	const fresh = await fetchOrder(request, o.id);
	expect(fresh.malfunction).toBe('Правка на другом месте');
	expect(fresh.checklist?.results[0]?.note).toBe('Скол');
	await inspect(page);
	await glass.getByRole('textbox').fill('Скол слева');
	await patchOrder(request, o.id, {
		checklist: { ...fresh.checklist!, note: 'Сверено с клиентом' }
	});
	await save(page);
	const conflict = page.getByRole('alertdialog', {
		name: 'Чек-лист изменён на другом рабочем месте'
	});
	await expect(conflict).toBeVisible();
	await conflict.getByRole('button', { name: 'Отмена' }).click();
	await expect(glass.getByRole('textbox')).toHaveValue('Скол слева');
	expect((await fetchOrder(request, o.id)).checklist?.note).toBe('Сверено с клиентом');
});

test('выбор из галереи и добавление порта для одного заказа не меняют общие шаблоны', async ({
	page,
	request
}) => {
	const o = await createOrder(request, { device_type: 'Телефон', model: uniq('Лайт') });
	const uploaded = await request.post('/api/v1/orders/' + o.id + '/attachments?name=detail.png', {
		headers: { 'Content-Type': 'application/octet-stream' },
		data: tinyPng(426)
	});
	expect(uploaded.ok()).toBeTruthy();
	const photo = await uploaded.json();
	await page.goto('/orders/' + o.id);
	await inspect(page);
	await wizard(page).getByRole('button', { name: 'Шаблоны' }).click();
	await page.getByRole('button', { name: 'Изменить только в заказе' }).click();
	await page.getByRole('button', { name: 'Добавить HDMI', exact: true }).click();
	await page.getByRole('button', { name: 'Применить к заказу' }).click();
	await item(page, 'HDMI').getByRole('button', { name: 'Исправно' }).click();
	await wizard(page)
		.getByRole('button', { name: /Фото дефектов/ })
		.click();
	await wizard(page).getByRole('button', { name: 'Добавить фото 1' }).click();
	const edit = page.getByRole('dialog', { name: 'Фото дефекта', exact: true });
	await edit.getByRole('textbox', { name: 'Описание дефекта' }).fill('Вмятина');
	await edit.getByRole('button', { name: 'Применить' }).click();
	await save(page);
	await expect(wizard(page)).toBeHidden();
	const current = await fetchOrder(request, o.id);
	expect(current.checklist?.photos[0]?.attachment_id).toBe(photo.id);
	const hdmi = current.checklist!.template.items.find((i) => i.icon === 'hdmi');
	expect(hdmi?.label).toBe('HDMI');
	expect(current.checklist!.results).toEqual([{ key: hdmi!.key, status: 'ok', note: '' }]);
	const other = await createOrder(request, { device_type: 'Телефон', model: uniq() });
	await page.goto('/orders/' + other.id);
	await inspect(page);
	await expect(item(page, 'Стекло экрана')).toBeVisible();
	await expect(item(page, 'HDMI')).toHaveCount(0);
});

test('последний раздел выделяется и отмена массового пропуска сохраняет отметки', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { device_type: 'Ноутбук', model: uniq() });
	await page.goto('/orders/' + order.id);
	await inspect(page);
	const d = wizard(page);
	const ports = d.getByRole('button', { name: /Разъёмы/ });
	await ports.click();
	await expect(ports).toHaveAttribute('aria-current', 'location');
	await item(page, 'HDMI').getByRole('button', { name: 'Исправно' }).click();
	const trigger = d.getByRole('button', { name: /^Пропустить \d+ провер/ });
	await trigger.press('Enter');
	const skip = skipDialog(page);
	await skip.getByRole('radio', { name: 'Не удалось разблокировать устройство' }).check();
	await page.keyboard.press('Escape');
	await expect(trigger).toBeFocused();
	await expect(progress(page)).toContainText('Пропущено 0');
	await trigger.press('Enter');
	await skip.getByRole('radio', { name: 'Своя причина' }).check();
	const reason = skip.getByRole('textbox', { name: 'Своя причина' });
	await reason.fill('Нет переходника');
	await reason.press('ControlOrMeta+Enter');
	await expect(item(page, 'USB-C').getByRole('button', { name: 'Пропущено' })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await d.getByRole('button', { name: 'Отменить пропуск' }).click();
	await expect(item(page, 'HDMI').getByRole('button', { name: 'Исправно' })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect(item(page, 'USB-C').getByRole('button', { pressed: true })).toHaveCount(0);
});

test('положение портов в заказе, отдельные отметки, сохранение при добавлении, сравнение при выдаче', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { device_type: 'Ноутбук', model: uniq() });
	await page.goto('/orders/' + order.id);
	await inspect(page);
	const d = wizard(page);
	const ports = d.getByRole('button', { name: /Разъёмы/ });
	const layout = page.getByRole('dialog', { name: 'Расположение разъёмов' });
	const position = async (label: string, ...sides: string[]) => {
		await item(page, label)
			.getByRole('button', { name: /Расположение/ })
			.click();
		for (const side of sides)
			await layout.getByRole('button', { name: 'Добавить ' + side }).click();
		await layout.getByRole('button', { name: 'Применить' }).click();
	};
	await ports.click();
	await position('USB-A', 'слева', 'слева', 'справа');
	const first = item(page, 'USB-A · слева 1');
	await expect(first).toBeInViewport();
	await first.getByRole('button', { name: 'Исправно' }).click();
	const second = item(page, 'USB-A · слева 2');
	await second.getByRole('button', { name: 'Дефект' }).click();
	await second.getByRole('textbox').fill('Погнут контакт');
	await item(page, 'USB-A · справа').getByRole('button', { name: 'Пропущено' }).click();
	await position('USB-A · справа', 'спереди', 'сзади');
	await expect(second.getByRole('textbox')).toHaveValue('Погнут контакт');
	await expect(item(page, 'USB-A · сзади').getByRole('button', { pressed: true })).toHaveCount(0);
	await save(page);
	await expect(d).toBeHidden();
	const saved = (await fetchOrder(request, order.id)).checklist!;
	expect(saved.results).toHaveLength(3);
	expect(saved.template.items.filter((i) => i.icon === 'usb-a')).toHaveLength(5);
	await inspect(page);
	await d.getByRole('button', { name: 'Выдача', exact: true }).click();
	await ports.click();
	await expect(second.getByText(/При приёме.*Погнут контакт/)).toBeVisible();
	await expect(second.getByRole('button', { pressed: true })).toHaveCount(0);
	await expect(item(page, 'USB-A · спереди').getByText(/При приёме/)).toHaveCount(0);
});

test('новый шаблон мастерской доступен в другом заказе и не переносит ответы', async ({
	page,
	request
}) => {
	const name = uniq('Проектор').slice(0, 48);
	const d = wizard(page);
	await page.goto('/settings');
	await page.getByRole('link', { name: 'Чек-листы', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'Чек-листы', level: 1 })).toBeVisible();
	await page.getByRole('button', { name: 'Новый шаблон' }).click();
	await page.getByRole('textbox', { name: 'Название шаблона' }).fill(name);
	await page.getByRole('button', { name: 'Добавить HDMI', exact: true }).click();
	await page.getByRole('button', { name: 'Сохранить шаблон' }).click();
	await expect(
		page.getByRole('button', { name: 'Редактировать ' + name, exact: true })
	).toBeVisible();
	const first = await createOrder(request, { device_type: 'Другое', model: uniq() });
	await page.goto('/orders/' + first.id);
	await inspect(page);
	await d.getByRole('button', { name: 'Шаблоны' }).click();
	await expect(page.getByRole('button', { name: 'Новый шаблон' })).toHaveCount(0);
	await page.getByRole('button', { name: 'Применить шаблон ' + name, exact: true }).click();
	await item(page, 'HDMI').getByRole('button', { name: 'Исправно' }).click();
	await save(page);
	await expect(d).toBeHidden();
	const second = await createOrder(request, { device_type: 'Другое', model: uniq() });
	await page.goto('/orders/' + second.id);
	await inspect(page);
	await d.getByRole('button', { name: 'Шаблоны' }).click();
	await page.getByRole('button', { name: 'Применить шаблон ' + name, exact: true }).click();
	await expect(item(page, 'HDMI')).toBeVisible();
	await expect(item(page, 'HDMI').getByRole('button', { pressed: true })).toHaveCount(0);
});

test('короткое окно при 150 % сохраняет название шаблона и действия при прокрутке проверок', async ({
	page
}) => {
	await page.setViewportSize({ width: 1024, height: 768 });
	await page.addInitScript(() =>
		localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
	);
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	await inspect(page);
	const dialog = wizard(page);
	const title = dialog.getByText('Универсальный', { exact: true });
	await item(page, 'Корпус и грани').getByRole('button', { name: 'Исправно' }).click();
	await item(page, 'Кнопки').getByRole('button', { name: 'Исправно' }).click();
	await item(page, 'Комплектность').getByRole('button', { name: 'Пропущено' }).click();
	const sections = dialog.getByRole('button', { name: 'Разделы' });
	const skip = dialog.getByRole('button', { name: 'Пропустить 2 проверки…' });
	await expect(title).toBeInViewport({ ratio: 0.98 });
	await expect(sections).toBeInViewport({ ratio: 0.98 });
	await expect(skip).toBeInViewport({ ratio: 0.98 });
	const menuBox = await sections.boundingBox();
	const skipBox = await skip.boundingBox();
	expect(Math.abs(menuBox!.y - skipBox!.y)).toBeLessThan(menuBox!.height / 2);
	await skip.click();
	const reason = skipDialog(page);
	await reason.getByRole('radio', { name: 'Устройство не включается' }).check();
	await reason.getByRole('button', { name: 'Пропустить', exact: true }).click();
	await item(page, 'Блок питания').scrollIntoViewIfNeeded();
	await expect(title).toBeInViewport({ ratio: 0.98 });
	await expect(dialog.getByRole('button', { name: 'Отменить пропуск' })).toBeInViewport({
		ratio: 0.98
	});
	await expect(dialog.getByRole('button', { name: 'Далее' })).toBeInViewport({ ratio: 0.98 });
});

test('при увеличении до 150 % с телефона видны все варианты ответа на первую проверку', async ({
	page,
	request
}) => {
	const order = await createOrder(request, { device_type: 'Ноутбук', model: uniq() });
	await page.setViewportSize({ width: 360, height: 780 });
	await page.addInitScript(() =>
		localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
	);
	await page.goto('/orders/' + order.id);
	await inspect(page);
	const body = item(page, 'Корпус и грани');
	await expect(body.getByRole('button', { name: 'Нет в модели' })).toBeInViewport({ ratio: 0.98 });
	await body.getByRole('button', { name: 'Нет в модели' }).click();
	const d = wizard(page);
	await expect(progress(page)).toContainText('Нет в модели 1');
	await page.setViewportSize({ width: 320, height: 640 });
	const skipButton = d.getByRole('button', { name: /^Пропустить \d+ провер/ });
	await expect(skipButton).toHaveText(/^\s*Пропустить \d+ провер(ки|ок|ку)…\s*$/);
	await expect(skipButton).toBeInViewport({ ratio: 0.98 });
	await expect(d.getByRole('button', { name: 'Далее' })).toBeInViewport({ ratio: 0.98 });
	await skipButton.click();
	const skip = skipDialog(page);
	await skip.getByRole('radio', { name: 'Клиент попросил не проверять' }).check();
	expect(await skip.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	await skip.getByRole('button', { name: 'Пропустить', exact: true }).click();
	const undo = d.getByRole('button', { name: 'Отменить пропуск' });
	await expect(undo).toBeInViewport({ ratio: 0.98 });
	await undo.click();
	await page.setViewportSize({ width: 360, height: 780 });
	await d.getByRole('button', { name: 'Далее' }).click();
	await expect(d.getByRole('button', { name: 'Загрузить фото' })).toBeInViewport();
	await d.getByRole('button', { name: 'Далее' }).click();
	await expect(d.getByText('Нет в модели · 1')).toBeVisible();
	await save(page);
	await expect(d).toBeHidden();
});
test('сохраняет состав для такой же модели и предлагает его на приёме без результатов и заметок', async ({
	page,
	request
}) => {
	const model = uniq('Про');
	const order = await createOrder(request, { device_type: 'Ноутбук', brand: 'Нова', model });
	await page.goto('/orders/' + order.id);
	await inspect(page);
	const d = wizard(page);
	await d.getByRole('button', { name: /Разъёмы/ }).click();
	await item(page, 'USB-C')
		.getByRole('button', { name: /Расположение/ })
		.click();
	await page.getByRole('button', { name: 'Добавить слева' }).click();
	await page.getByRole('button', { name: 'Добавить справа' }).click();
	await page.getByRole('button', { name: 'Применить', exact: true }).click();
	const left = item(page, 'USB-C · слева');
	await left.getByRole('button', { name: 'Дефект' }).click();
	await left.getByRole('textbox').fill('Люфт');
	await d.getByRole('button', { name: 'Шаблоны' }).click();
	await page.getByRole('button', { name: 'Сохранить как шаблон' }).click();
	await expect(page.getByRole('checkbox', { name: /Предлагать для/ })).toBeChecked();
	await page.getByRole('button', { name: 'Сохранить шаблон' }).click();
	await expect(left.getByRole('textbox')).toHaveValue('Люфт');
	await save(page);
	await expect(d).toBeHidden();
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	await intake.getByRole('combobox', { name: /^Тип устройства/ }).fill('Ноутбук');
	await intake.getByRole('combobox', { name: /^Бренд/ }).fill('нова');
	await intake.getByRole('combobox', { name: /^Модель/ }).fill(model);
	await inspect(page);
	await expect(left).toBeVisible();
	await expect(item(page, 'USB-C · справа')).toBeVisible();
	await expect(left.getByRole('textbox')).toHaveCount(0);
	await expect(left.getByRole('button', { pressed: true })).toHaveCount(0);
	await expect(progress(page)).toContainText('Проверено 0 из');
	await expect(d.getByRole('button', { name: /Фото дефектов.*0/ })).toBeVisible();
});

test('в настройках можно привязать две копии к модели и выбрать одну из них в заказе', async ({
	page,
	request
}) => {
	const model = uniq('Atlas');
	const base = uniq('Тестовая');
	const name = base.slice(0, 35);
	await page.goto('/settings/checklists');
	await page.getByRole('button', { name: 'Копировать Ноутбук', exact: true }).click();
	const edit = page.getByRole('dialog', { name: 'Шаблон мастерской' });
	const saveTemplate = async () => {
		await edit.getByRole('button', { name: 'Сохранить шаблон' }).click();
		await expect(edit).toBeHidden();
	};
	await edit.getByRole('textbox', { name: 'Название шаблона' }).fill(name);
	const bindModel = async () => {
		await edit.getByRole('checkbox', { name: 'Предлагать для модели' }).click();
		for (const [label, value] of [
			['Тип устройства', 'Ноутбук'],
			['Бренд', 'Нова'],
			['Модель', model]
		] as const) {
			const box = edit.getByRole('combobox', { name: new RegExp('^' + label) });
			await box.fill(value);
			await box.press('Tab');
		}
	};
	await bindModel();
	await saveTemplate();
	await page.getByRole('button', { name: 'Копировать ' + name, exact: true }).click();
	const second = name + ' второй';
	await edit.getByRole('textbox', { name: 'Название шаблона' }).fill(second);
	await bindModel();
	await saveTemplate();
	const order = await createOrder(request, { device_type: 'Ноутбук', brand: 'Нова', model });
	await page.goto('/orders/' + order.id);
	await inspect(page);
	const d = wizard(page);
	const choose = d.getByRole('button', { name: 'Выбрать', exact: true });
	await expect(choose).toBeVisible();
	await d.getByRole('button', { name: /^Пропустить \d+ провер/ }).click();
	const reason = skipDialog(page);
	await reason.getByRole('radio', { name: 'Клиент попросил не проверять' }).check();
	await reason.getByRole('button', { name: 'Пропустить', exact: true }).click();
	await expect(choose).toBeHidden();
	await d.getByRole('button', { name: 'Отменить пропуск' }).click();
	await expect(choose).toBeVisible();
	await choose.click();
	await expect(page.getByRole('heading', { name: 'Для Нова ' + model })).toBeVisible();
	await page.getByRole('button', { name: 'Применить шаблон ' + second, exact: true }).click();
	await expect(d.getByText(second, { exact: true })).toBeVisible();
});

test('новый разъём сохраняется как шаблон только после приёма и открывается у той же модели без ответов', async ({
	page,
	request
}) => {
	const model = uniq('ThinkPad');
	const name = 'Ноутбук Lenovo ' + model;
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	const dialog = wizard(page);
	const device = async () => {
		await intake.getByRole('combobox', { name: /^Тип устройства/ }).fill('Ноутбук');
		await intake.getByRole('combobox', { name: /^Бренд/ }).fill('Lenovo');
		await intake.getByRole('combobox', { name: /^Модель/ }).fill(model);
		await intake.getByRole('textbox', { name: /^Неисправность/ }).fill('Проверить питание');
	};
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	await intake.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	await intake.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Приёмка'));
	await device();
	await inspect(page);
	await item(page, 'Включение').getByRole('button', { name: 'Исправно' }).click();
	await dialog.getByRole('button', { name: /Разъёмы/ }).click();
	const add = dialog.getByRole('button', { name: 'Добавить разъём', exact: true });
	await expect(add).toBeInViewport();
	await add.click();
	await page.getByRole('button', { name: 'Добавить Thunderbolt', exact: true }).click();
	const port = item(page, 'Thunderbolt');
	await port.getByRole('button', { name: 'Дефект' }).click();
	await port.getByRole('textbox').fill('Люфт');
	await expect(dialog.getByRole('checkbox', { name: new RegExp(name) })).toBeChecked();
	await save(page);
	await expect(dialog).toBeHidden();
	const option = intake.getByRole('checkbox', { name: new RegExp(name) });
	await expect(option).toBeChecked();
	await page.reload();
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	await expect(option).toBeChecked();
	const library = async () =>
		(await (await request.get('/api/v1/checklist-templates')).json()).templates;
	expect(await library()).not.toContainEqual(expect.objectContaining({ name }));
	const created = page.waitForResponse(
		(r) => r.request().method() === 'POST' && r.url().endsWith('/api/v1/orders')
	);
	await intake.getByRole('button', { name: 'Ещё устройство' }).click();
	const { id } = await (await created).json();
	const order = await fetchOrder(request, id);
	expect(order.checklist?.results).toHaveLength(2);
	await expect.poll(library).toContainEqual({
		id: expect.any(String),
		name,
		device: { device_type: 'Ноутбук', brand: 'Lenovo', model },
		items: order.checklist?.template.items
	});
	await expect(option).toHaveCount(0);
	await device();
	await inspect(page);
	await expect(dialog.getByText(name, { exact: true })).toBeVisible();
	await expect(port.getByRole('textbox')).toHaveCount(0);
	await expect(progress(page)).toContainText('Проверено 0 из');
	await port.getByRole('button', { name: /Расположение/ }).click();
	await page.getByRole('button', { name: 'Добавить слева' }).click();
	await page.getByRole('button', { name: 'Применить', exact: true }).click();
	await expect(item(page, 'Thunderbolt · слева')).toBeVisible();
	await dialog.getByRole('checkbox', { name: /Обновить шаблон/ }).uncheck();
	await save(page);
	await expect(option).not.toBeChecked();
	await intake.getByRole('button', { name: /^Принять(?:\s*(?:Ctrl|⌘)|$)/ }).click();
	await expect(intake).toBeHidden();
	await page.goto('/settings/checklists');
	await page.getByRole('button', { name: 'Редактировать ' + name, exact: true }).click();
	const editor = page.getByRole('dialog', { name: 'Шаблон мастерской' });
	await expect(
		editor.getByRole('button', { name: 'Изменить Thunderbolt', exact: true })
	).toBeVisible();
});

test('после «Изменить только в заказе» добавление разъёма не включает автосохранение', async ({
	page,
	browserName
}) => {
	// Три открытия осмотра в одном черновике. На CI WebKit может ждать стабильности кнопок больше секунды за клик.
	if (browserName === 'webkit' && process.env.CI) test.setTimeout(60_000);
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	await intake.getByRole('combobox', { name: /^Тип устройства/ }).fill('Ноутбук');
	await intake.getByRole('combobox', { name: /^Бренд/ }).fill('Нова');
	await intake.getByRole('combobox', { name: /^Модель/ }).fill(uniq());
	await inspect(page);
	const dialog = wizard(page);
	await dialog.getByRole('button', { name: 'Шаблоны' }).click();
	await page.getByRole('button', { name: 'Изменить только в заказе' }).click();
	await page.getByRole('button', { name: 'Добавить VGA', exact: true }).click();
	await page.getByRole('button', { name: 'Применить к заказу' }).click();
	await save(page);
	await expect(dialog).toBeHidden();
	await inspect(page);
	await dialog.getByRole('button', { name: 'Добавить разъём', exact: true }).click();
	await page.getByRole('button', { name: 'Добавить Thunderbolt', exact: true }).click();
	await expect(item(page, 'VGA')).toBeVisible();
	await expect(item(page, 'Thunderbolt')).toBeVisible();
	await expect(dialog.getByRole('checkbox', { name: /Сохранить шаблон/ })).not.toBeChecked();
	await dialog.getByRole('button', { name: 'Шаблоны' }).click();
	const original = page.getByRole('button', { name: 'Применить шаблон Ноутбук', exact: true });
	await expect(original).not.toHaveAttribute('aria-current', 'true');
	await original.click();
	const replace = page.getByRole('alertdialog', { name: 'Заменить форму?' });
	await replace.getByRole('button', { name: 'Отмена' }).click();
	await expect(item(page, 'Thunderbolt')).toBeVisible();
	await dialog.getByRole('button', { name: 'Шаблоны' }).click();
	await original.click();
	await replace.getByRole('button', { name: 'Заменить' }).click();
	await expect(item(page, 'Thunderbolt')).toHaveCount(0);
	await expect(dialog.getByRole('checkbox', { name: /Сохранить шаблон/ })).toHaveCount(0);
	await save(page);
	await expect(dialog).toBeHidden();
	await expect(intake.getByRole('checkbox', { name: /Сохранить шаблон/ })).toHaveCount(0);
	await inspect(page);
	await dialog.getByRole('button', { name: 'Добавить разъём', exact: true }).click();
	await page.getByRole('button', { name: 'Добавить VGA', exact: true }).click();
	await expect(dialog.getByRole('checkbox', { name: /Сохранить шаблон/ })).not.toBeChecked();
});

test('ошибка библиотеки не отменяет приём и не теряет добавленный в заказ разъём', async ({
	page,
	request
}) => {
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	await intake.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Приёмка'));
	await intake.getByRole('combobox', { name: /^Тип устройства/ }).fill('Ноутбук');
	await inspect(page);
	const dialog = wizard(page);
	await dialog.getByRole('button', { name: 'Добавить разъём' }).click();
	await page.getByRole('button', { name: 'Добавить VGA', exact: true }).click();
	await save(page);
	await expect(dialog).toBeHidden();
	const model = uniq('Новая');
	await intake.getByRole('combobox', { name: /^Бренд/ }).fill('Нова');
	await intake.getByRole('combobox', { name: /^Модель/ }).fill(model);
	await intake.getByRole('textbox', { name: /^Неисправность/ }).fill('Не работает VGA');
	await expect(intake.getByRole('checkbox', { name: new RegExp(model) })).toBeChecked();
	await page.route('**/api/v1/checklist-templates', (route) =>
		route.request().method() === 'PUT' ? route.abort() : route.continue()
	);
	const created = page.waitForResponse(
		(r) => r.request().method() === 'POST' && r.url().endsWith('/api/v1/orders')
	);
	await intake.getByRole('button', { name: /^Принять(?:\s*(?:Ctrl|⌘)|$)/ }).click();
	const { id } = await (await created).json();
	await expect(intake).toBeHidden();
	await expect(
		page.getByText('Заказ № ' + id + ' принят. Не удалось сохранить шаблон.', { exact: false })
	).toBeVisible();
	const accepted = await fetchOrder(request, id);
	expect(accepted.checklist?.template.items).toContainEqual(
		expect.objectContaining({ label: 'VGA' })
	);
});
