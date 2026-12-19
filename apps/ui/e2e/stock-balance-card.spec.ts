import { expect, test } from '@playwright/test';
import type { StockItem } from '$api/StockItem';
import { uniq } from './support/api';

test('В панели на телефоне назначают точку и меняют только её остаток', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	const pointName = uniq('Мастерская у центральной площади');
	const made = await request.post('/api/v1/service-points', { data: { name: pointName } });
	await expect(made).toBeOK();
	const point = (await made.json()).id as number;
	const name = uniq('Плата питания');
	const add = await request.post('/api/v1/stock', { data: { name, quantity: 3 } });
	await expect(add).toBeOK();
	const item: StockItem = await add.json();
	await page.goto(`/stock?item=${item.id}`);
	const panel = page.getByRole('dialog', { name, exact: true });
	const stock = panel.getByRole('region', { name: 'Остатки и хранение' });
	await expect(panel.getByRole('heading', { level: 3 })).toHaveText([
		/Остатки и хранение/,
		/Цена и закупка/,
		/Поставщики/,
		/Запчасть/,
		/Совместимость/,
		/Примечание/,
		/Фото/,
		/История/
	]);
	await expect(stock.getByRole('button', { name: /Уменьшить остаток/ })).toBeInViewport();
	await stock.getByRole('button', { name: 'Указать точку' }).click();
	const assign = page.getByRole('dialog', { name: 'Указать точку хранения' });
	await assign.getByRole('combobox', { name: 'Куда' }).click();
	await page.getByRole('option', { name: pointName, exact: true }).click();
	await assign.getByRole('textbox', { name: 'Количество' }).fill('2');
	await assign.getByRole('button', { name: 'Указать точку' }).click();
	await expect(assign).toBeHidden();
	const local = stock.getByRole('group', { name: pointName });
	await expect(local.getByRole('button', { name: /Изменить остаток/ })).toHaveText('2');
	await expect(stock).toContainText('Всего 3 шт.');
	await local.getByRole('button', { name: /Уменьшить остаток/ }).click();
	const form = page.getByRole('dialog', { name: 'Списание', exact: true });
	await form.getByRole('combobox', { name: 'Причина' }).click();
	await page.getByRole('option', { name: 'Пересчёт', exact: true }).click();
	await form.getByRole('button', { name: 'Сохранить остаток' }).click();
	await expect(form).toBeHidden();
	await expect(stock).toContainText('Всего 2 шт.');
	await expect(local.getByRole('button', { name: /Изменить остаток/ })).toHaveText('1');
	await page.reload();
	await expect(stock).toContainText('Всего 2 шт.');
	await expect(stock.getByRole('group', { name: 'Без точки' })).toContainText('Не разложено: 1');
	await expect(panel.getByText(`Остаток «${pointName}» — 2 → 1 шт.`)).toBeVisible();
	expect(await panel.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	const saved: StockItem = await (await request.get(`/api/v1/stock/${item.id}`)).json();
	expect(saved.balances).toEqual(
		expect.arrayContaining([
			expect.objectContaining({ service_point_id: point, quantity: 1 }),
			expect.objectContaining({ service_point_id: null, quantity: 1 })
		])
	);
});

test('Снятие последней детали из ячейки можно отменить и подтвердить', async ({
	page,
	request
}) => {
	const code = 'Z' + uniq().slice(-6).toUpperCase();
	const made = await request.post('/api/v1/stock/racks', {
		data: { code, label: '', shelves: 1, cells_per_shelf: 2, service_point_id: null }
	});
	await expect(made).toBeOK();
	const rack = await made.json();
	const name = uniq('Модуль управления');
	const created = await request.post('/api/v1/stock', {
		data: { name, quantity: 1, place: { rack_id: rack.id, shelf: 1, cell: 2 } }
	});
	await expect(created).toBeOK();
	const item: StockItem = await created.json();
	await page.goto(`/stock?item=${item.id}`);
	const stock = page.getByRole('region', { name: 'Остатки и хранение' });
	const less = stock.getByRole('button', { name: /Уменьшить остаток/ });
	await less.click();
	const confirm = page.getByRole('dialog', { name: 'Списание', exact: true });
	await expect(confirm).toContainText(code + '-2');
	await confirm.getByRole('button', { name: 'Отмена' }).click();
	await expect(stock).toContainText('Всего 1 шт.');
	await less.click();
	await expect(confirm).toContainText('Стоимость не учтена');
	await confirm.getByRole('button', { name: 'Списать', exact: true }).click();
	await expect(less).toBeDisabled();
	await expect(stock).toContainText('Всего 0 шт.');
	await stock.getByRole('button', { name: /Увеличить остаток/ }).click();
	await page
		.getByRole('dialog', { name: 'Поступление', exact: true })
		.getByRole('button', { name: 'Сохранить остаток' })
		.click();
	await expect(stock).toContainText('Всего 1 шт.');
	const saved: StockItem = await (await request.get(`/api/v1/stock/${item.id}`)).json();
	expect(saved).toMatchObject({ quantity: 1, unplaced: 1, places: [], version: item.version + 2 });
});

test('Одна карточка на двух точках без шкафов и ячеек', async ({ page, request }) => {
	const name = uniq('Клавиатура');
	const a = uniq('Центр');
	const b = uniq('Север');
	for (const point of [a, b]) {
		const made = await request.post('/api/v1/service-points', { data: { name: point } });
		expect(made.ok(), await made.text()).toBe(true);
	}
	await page.goto('/stock');
	await page.getByRole('button', { name: 'Добавить позицию' }).click();
	const add = page.getByRole('dialog', { name: 'Новая позиция' });
	await add.getByRole('combobox', { name: 'Наименование' }).fill(name);
	await add.getByRole('textbox', { name: 'Количество' }).fill('7');
	await add.getByRole('combobox', { name: 'Точка', exact: true }).click();
	await page.getByRole('option', { name: a, exact: true }).click();
	await add.getByRole('button', { name: 'Добавить', exact: true }).click();
	const card = page.getByRole('dialog', { name, exact: true });
	await expect(card).toContainText(a);
	await card.getByRole('button', { name: 'Переместить', exact: true }).click();
	const move = page.getByRole('dialog', { name: 'Переместить между точками' });
	await move.getByRole('combobox', { name: 'Куда', exact: true }).click();
	await page.getByRole('option', { name: b, exact: true }).click();
	await move.getByRole('textbox', { name: 'Количество' }).fill('2');
	await move.getByRole('button', { name: 'Переместить', exact: true }).click();
	await expect(move).toBeHidden();
	await page.reload();
	await expect(card).toContainText(a);
	await expect(card).toContainText(b);
	const response = await request.get('/api/v1/stock', { params: { query: name } });
	const items: StockItem[] = (await response.json()).items;
	expect(items).toHaveLength(1);
	const item = items[0]!;
	expect(item.quantity).toBe(7);
	expect(item.places).toHaveLength(0);
	expect(item.balances.map((v) => v.unplaced).sort()).toEqual([2, 5]);
});
