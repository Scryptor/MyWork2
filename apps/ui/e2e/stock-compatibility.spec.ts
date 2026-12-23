import { expect, test } from '@playwright/test';
import { createOrder, uniq } from './support/api';

test('Один артикул по дополнительной модели на карте, при приёме и в заказе до нулевого остатка', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1440, height: 850 });
	const code = 'C' + uniq().slice(-6).toUpperCase();
	const cell = code + '-1';
	const name = uniq('Разъём');
	const brand = 'Лира';
	const model = uniq('Z5');
	const rack = await request.post('/api/v1/stock/racks', {
		data: { code, label: uniq('Шкаф'), shelves: 1, cells_per_shelf: 2, service_point_id: null }
	});
	expect(rack.ok(), await rack.text()).toBe(true);
	await page.goto('/stock');
	await page.getByRole('button', { name: 'Добавить позицию' }).click();
	const form = page.getByRole('dialog', { name: 'Новая позиция' });
	await form.getByRole('combobox', { name: 'Наименование' }).fill(name);
	await form.getByRole('combobox', { name: 'Бренд', exact: true }).fill('Кит');
	await form.getByRole('textbox', { name: 'Модель' }).fill('M2');
	await form.getByRole('textbox', { name: 'Количество' }).fill('1');
	await form.getByRole('combobox', { name: 'Ячейка' }).fill(cell);
	await page.getByRole('option', { name: cell }).click();
	await form.getByRole('button', { name: 'Добавить бренд' }).click();
	await form.getByRole('combobox', { name: 'Совместимый бренд' }).fill(brand);
	await form.getByRole('combobox', { name: 'Совместимые модели' }).fill(model + ', Z6');
	await form.getByRole('button', { name: 'Добавить', exact: true }).click();
	const panel = page.getByRole('dialog', { name, exact: true });
	await panel.getByRole('button', { name: 'Убрать Лира Z6' }).click();
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await expect(panel.getByText(/Изменено: совместимость/)).toBeVisible();
	await page.reload();
	await expect(panel.getByText(model, { exact: true })).toBeVisible();
	await expect(panel.getByText('Z6', { exact: true })).toHaveCount(0);
	await panel.getByRole('button', { name: 'Добавить модель для Лира' }).click();
	await panel.getByRole('combobox', { name: 'Совместимые модели' }).fill('A515, A525');
	await page.keyboard.press('Tab');
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
	await page.getByRole('searchbox', { name: 'Фильтр списка' }).fill(model.toLowerCase());
	const result = page
		.getByRole('grid', { name: 'Склад' })
		.getByRole('row')
		.filter({ hasText: name });
	await expect(result).toHaveCount(1);
	await expect(result).toContainText(brand + ' ' + model);
	await result.click();
	await expect(panel.getByRole('button', { name: 'Убрать Лира A515' })).toBeVisible();
	await expect(panel.getByRole('button', { name: 'Убрать Лира A525' })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
	await page.getByRole('tab', { name: 'Карта' }).click();
	await expect(page.getByRole('button', { name: cell + ', 1 позиция' })).toHaveAttribute(
		'data-found',
		''
	);
	await page.goto('/orders');
	await expect(page.getByRole('grid')).toBeVisible();
	await page.keyboard.press('n');
	const sheet = page.getByRole('dialog', { name: 'Новый заказ' });
	await sheet.getByRole('combobox', { name: /^Модель/ }).fill(model);
	await page.keyboard.press('Tab');
	const list = sheet.getByRole('list', { name: 'Совместимые запчасти' });
	await expect(list).toContainText(brand + ' ' + model);
	await expect(list).toContainText(cell);

	const order = await createOrder(request, { brand, model });
	await page.goto('/orders?q=' + encodeURIComponent(model) + '&chips=all');
	await page.getByRole('gridcell', { name: String(order.id), exact: true }).click();
	const parts = page.getByRole('region', { name: 'Запчасти', exact: true });
	// В двух колонках запчасти доступны сразу, без раскрытия секции.
	const open = parts.getByRole('button', { name: 'Добавить со склада' });
	await expect(open).toBeVisible();
	await open.click();
	const pick = page.getByRole('dialog', { name: 'Запчасть со склада' });
	const filter = pick.getByRole('radio', { name: 'Для ' + brand + ' ' + model });
	await expect(pick.getByRole('radio', { name: 'Весь склад' })).toBeChecked();
	await filter.check();
	const row = pick.getByRole('button', { name: new RegExp(name) });
	await expect(row).toContainText(brand + ' ' + model);
	await expect(row).toContainText(cell);
	await row.click();
	const send = pick.getByRole('button', { name: 'Списать', exact: true });
	await send.click();
	await expect(pick).toBeHidden();
	await expect(parts.getByRole('listitem')).toContainText(name);
	await page.goto('/orders/' + order.id);
	await open.click();
	await filter.check();
	await expect(row).toContainText('0 шт.');
	await expect(row).toBeDisabled();
	await expect(send).toBeDisabled();
});
