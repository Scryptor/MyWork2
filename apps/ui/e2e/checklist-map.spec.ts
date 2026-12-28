import { expect, type Locator, type Page } from '@playwright/test';
import { test } from './support/intake';
import { createOrder, fetchOrder, uniq, uniqPhone } from './support/api';

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Чек-лист устройства' });
const editor = (page: Page) => page.getByRole('dialog', { name: 'Расположение разъёмов' });
const button = (scope: Page | Locator, name: string) =>
	scope.getByRole('button', { name, exact: true });
const label = (n: number) => 'USB-C · слева ' + n;
const row = (page: Page, n: number) =>
	dialog(page).getByRole('group', { name: label(n), exact: true });
const ports = {
	template: {
		id: 'speaker',
		name: 'Колонка',
		items: [1, 2].map((n) => ({
			key: 'port-' + n,
			label: label(n),
			group: 'Разъёмы',
			icon: 'usb-c'
		}))
	},
	results: [{ key: 'port-1', status: 'defect' as const, note: 'Пропадает контакт' }],
	note: '',
	photos: []
};

async function open(page: Page, id: number) {
	await page.goto('/orders/' + id);
	await button(page, 'Чек-лист').click();
	await expect(dialog(page)).toBeVisible();
}

test('обычный приём и карточка заказа обходятся без запросов к шаблонам и истории проверок', async ({
	page,
	request
}) => {
	const requests: string[] = [];
	page.on('request', (r) => {
		if (r.url().includes('/checklist-templates')) requests.push(r.url());
	});
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	await intake.getByRole('combobox', { name: 'Телефон', exact: true }).fill(uniqPhone());
	await intake.getByRole('combobox', { name: 'ФИО', exact: true }).fill(uniq('Приёмка'));
	await intake.getByRole('combobox', { name: /^Тип устройства/ }).fill('Ноутбук');
	await intake.getByRole('combobox', { name: /^Бренд/ }).fill('Lenovo');
	await intake.getByRole('combobox', { name: /^Модель/ }).fill(uniq('X550'));
	await intake.getByRole('textbox', { name: /^Неисправность/ }).fill('Шум вентилятора');
	const response = page.waitForResponse(
		(r) => r.request().method() === 'POST' && r.url().endsWith('/api/v1/orders')
	);
	await intake.getByRole('button', { name: /^Принять(?:\s*(?:Ctrl|⌘)|$)/ }).click();
	const { id } = await (await response).json();
	await expect(intake).toBeHidden();
	await page.goto('/orders/' + id);
	await expect(button(page, 'Чек-лист')).toBeVisible();
	const order = await fetchOrder(request, id);
	expect(order.checklist).toBeNull();
	expect(order.outgoing_checklist).toBeNull();
	expect(requests).toEqual([]);
});

test.describe('Настройки на сенсорном экране', () => {
	test.use({ hasTouch: true });
	test('один шаблон из настроек открывается на двух моделях с разным написанием бренда', async ({
		page,
		request
	}) => {
		const name = uniq('Проверка');
		const models = [uniq('X550'), uniq('X560')];
		await page.goto('/settings/checklists');
		await button(page, 'Копировать Ноутбук').click();
		const edit = page.getByRole('dialog', { name: 'Шаблон мастерской' });
		await edit.getByRole('textbox', { name: 'Название шаблона' }).fill(name);
		await edit.getByRole('checkbox', { name: 'Предлагать для модели' }).check();
		for (const [label, value] of [
			[/^Тип устройства/, 'Ноутбук'],
			[/^Бренд/, 'Lenovo'],
			[/^Модель/, models[0]!]
		] as const) {
			const box = edit.getByRole('combobox', { name: label });
			await box.fill(value);
			await box.press('Tab');
		}
		await button(edit, 'Добавить модель').click();
		await edit.getByRole('combobox', { name: /^Модель/ }).fill(models[1]!);
		await page.setViewportSize({ width: 320, height: 640 });
		await expect(edit.getByRole('button', { name: 'Свой пункт', exact: true })).toBeVisible();
		await expect(button(edit, 'Сохранить шаблон')).toBeInViewport({ ratio: 1 });
		await button(edit, 'Сохранить шаблон').click();
		await expect(edit).toBeHidden();
		await page.setViewportSize({ width: 1280, height: 720 });
		for (const model of models) {
			const order = await createOrder(request, { device_type: 'Ноутбук', brand: 'LENOVO', model });
			await open(page, order.id);
			await expect(dialog(page).getByText(name, { exact: true })).toBeVisible();
			await button(dialog(page), 'Закрыть').click();
		}
	});
});

test('при следующем приёме предлагает использованный шаблон без переноса ответов', async ({
	page,
	request
}) => {
	const model = uniq('X550');
	const device = { device_type: 'Ноутбук', brand: 'Lenovo', model };
	const first = await createOrder(request, device);
	await open(page, first.id);
	await button(dialog(page), 'Шаблоны').click();
	await button(page, 'Применить шаблон Универсальный').click();
	const power = dialog(page).getByRole('group', { name: 'Включение', exact: true });
	await button(power, 'Дефект').click();
	await power.getByRole('textbox').fill('Нет реакции на кнопку');
	await button(dialog(page), 'Сохранить').click();
	await expect(dialog(page)).toBeHidden();
	const second = await createOrder(request, {
		...device,
		brand: 'LENOVO',
		model: model.toLowerCase()
	});
	await open(page, second.id);
	await expect(dialog(page).getByText('Универсальный', { exact: true })).toBeVisible();
	await expect(power.getByRole('button', { pressed: true })).toHaveCount(0);
	await expect(power.getByRole('textbox')).toHaveCount(0);
	await button(dialog(page), 'Закрыть').click();
	await expect(dialog(page)).toBeHidden();
	expect((await fetchOrder(request, second.id)).checklist).toBeNull();
	const similar = await createOrder(request, { ...device, model: model + 'A' });
	await open(page, similar.id);
	await expect(dialog(page).getByText('Ноутбук', { exact: true })).toBeVisible();
});

test('на стрелках меняет местами одинаковые гнёзда, сохраняя дефект у выбранного', async ({
	page,
	request
}) => {
	const order = await createOrder(request, {
		device_type: 'Колонка',
		model: uniq(),
		checklist: ports
	});
	await open(page, order.id);
	await button(row(page, 1), 'Расположение — ' + label(1)).click();
	const layout = editor(page);
	const first = button(layout, 'Переместить ' + label(1));
	const second = button(layout, 'Переместить ' + label(2));
	await expect(first).toBeVisible();
	await first.focus();
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowUp');
	await expect(button(layout, 'Отменить перемещение')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(layout).toBeVisible();
	await expect(button(layout, 'Отменить перемещение')).toHaveCount(0);
	await first.focus();
	await page.keyboard.press('Enter');
	const marker = await first.elementHandle();
	const other = await second.elementHandle();
	const y = async (el: typeof marker) =>
		el.evaluate((node) => {
			const box = node.getBoundingClientRect();
			return box.top + box.height / 2;
		});
	const otherY = await y(other);
	expect(await y(marker)).toBeGreaterThan(otherY);
	for (let i = 0; i < 140 && (await y(marker)) >= otherY; i++) await page.keyboard.press('ArrowUp');
	expect(await y(marker)).toBeLessThan(otherY);
	await page.keyboard.press('Enter');
	await button(layout, 'Применить').click();
	await expect(row(page, 2).getByRole('textbox')).toHaveValue('Пропадает контакт');
	await expect(row(page, 1).getByRole('textbox')).toHaveCount(0);
	await button(dialog(page), 'Сохранить').click();
	await expect(dialog(page)).toBeHidden();
	const saved = (await fetchOrder(request, order.id)).checklist!;
	expect(saved.results).toEqual(ports.results);
	expect(saved.template.items.find((i) => i.key === 'port-1')).toMatchObject({
		label: label(2),
		position: { side: 'left', offset: expect.any(Number) }
	});
	await page.setViewportSize({ width: 320, height: 640 });
	await open(page, order.id);
	await dialog(page)
		.getByRole('button', { name: /^Показать USB-C · слева 2/ })
		.click();
	await expect(row(page, 2).getByRole('textbox')).toHaveValue('Пропадает контакт');
	await expect(button(row(page, 2), 'Дефект')).toHaveAttribute('aria-pressed', 'true');
	await button(dialog(page), 'Выдача').click();
	await expect(row(page, 2).getByText(/При приёме.*Пропадает контакт/)).toBeVisible();
	await expect(row(page, 2).getByRole('button', { pressed: true })).toHaveCount(0);
});

test('при публикации из выдачи исправленный разъём сохраняет историю дефекта', async ({
	page,
	request
}) => {
	const order = await createOrder(request, {
		device_type: 'Колонка',
		model: uniq(),
		checklist: ports
	});
	await open(page, order.id);
	const wizard = dialog(page);
	await button(wizard, 'Выдача').click();
	await button(row(page, 1), 'Исправно').click();
	await button(wizard, 'Шаблоны').click();
	await button(page, 'Сохранить как шаблон').click();
	await button(page, 'Сохранить шаблон').click();
	await button(wizard, 'Сохранить').click();
	await expect(wizard).toBeHidden();
	await open(page, order.id);
	await button(wizard, 'Выдача').click();
	await expect(button(row(page, 1), 'Исправно')).toHaveAttribute('aria-pressed', 'true');
	await expect(row(page, 1).getByText(/При приёме.*Пропадает контакт/)).toBeVisible();
	await wizard.getByRole('button', { name: /Итоги/ }).click();
	await expect(wizard.getByText('Не перепроверено')).toHaveCount(0);
});

test('смена ширины не меняет места гнёзд и не зацикливает перерисовку', async ({
	page,
	request
}) => {
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	const order = await createOrder(request, {
		device_type: 'Колонка',
		model: uniq(),
		checklist: ports
	});
	await open(page, order.id);
	await button(row(page, 1), 'Расположение — ' + label(1)).click();
	const layout = editor(page);
	const first = button(layout, 'Переместить ' + label(1));
	await expect(first).toBeVisible();
	for (const width of [390, 320, 1366]) {
		await page.setViewportSize({ width, height: 844 });
		await expect(first).toBeInViewport();
		await expect(button(layout, 'Применить')).toBeDisabled();
		await page.evaluate(
			() =>
				new Promise<void>((done) =>
					requestAnimationFrame(() => requestAnimationFrame(() => done()))
				)
		);
	}
	await button(layout, 'Отмена').click();
	await expect(row(page, 1).getByRole('textbox')).toHaveValue('Пропадает контакт');
	expect(errors).toEqual([]);
});

test('отмена перетаскивания мышью оставляет гнездо и его результат на месте', async ({
	page,
	request
}) => {
	const order = await createOrder(request, {
		device_type: 'Колонка',
		model: uniq(),
		checklist: ports
	});
	await open(page, order.id);
	await button(row(page, 1), 'Расположение — ' + label(1)).click();
	const layout = editor(page);
	const first = button(layout, 'Переместить ' + label(1));
	await expect(first).toBeVisible();
	await first.scrollIntoViewIfNeeded();
	const before = (await first.boundingBox())!;
	await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2);
	await page.mouse.down();
	await page.mouse.move(before.x + 100, before.y + 110, { steps: 10 });
	await page.mouse.up();
	await expect(button(layout, 'Подтвердить перемещение')).toBeInViewport();
	await button(layout, 'Отменить перемещение').click();
	await expect.poll(async () => (await first.boundingBox())!.x).toBeCloseTo(before.x, 0);
	await button(layout, 'Отмена').click();
	await expect(row(page, 1).getByRole('textbox')).toHaveValue('Пропадает контакт');
	await button(dialog(page), 'Закрыть').click();
	await expect(dialog(page)).toBeHidden();
	expect((await fetchOrder(request, order.id)).version).toBe(order.version);
});

test.describe('Перемещение касанием', () => {
	test.use({ hasTouch: true, viewport: { width: 320, height: 640 } });

	test('экранные стрелки двигают выбранное гнездо и не затрагивают соседнее', async ({
		page,
		request
	}) => {
		const items = ports.template.items.map((item, index) => ({
			...item,
			position: { side: 'left' as const, offset: index === 0 ? 1200 : 8200 }
		}));
		const order = await createOrder(request, {
			device_type: 'Колонка',
			model: uniq(),
			checklist: { ...ports, template: { ...ports.template, items } }
		});
		await open(page, order.id);
		await button(row(page, 1), 'Расположение — ' + label(1)).tap();
		const layout = editor(page);
		const first = button(layout, 'Переместить ' + label(1));
		await expect(first).toBeVisible();
		await first.tap();
		await button(layout, 'Сдвинуть вверх').tap();
		const confirm = button(layout, 'Подтвердить перемещение');
		await expect(confirm).toBeInViewport();
		await confirm.tap();
		await button(layout, 'Применить').tap();
		await button(dialog(page), 'Сохранить').tap();
		await expect(dialog(page)).toBeHidden();
		const saved = (await fetchOrder(request, order.id)).checklist!;
		expect(saved.results).toEqual(ports.results);
		const moved = saved.template.items.find((i) => i.key === 'port-1');
		expect(moved?.position?.side).toBe('left');
		expect(moved?.position?.offset).toBeGreaterThan(1200);
		expect(moved?.position?.offset).toBeLessThan(8200);
		expect(saved.template.items.find((i) => i.key === 'port-2')).toEqual(items[1]);
	});
});
