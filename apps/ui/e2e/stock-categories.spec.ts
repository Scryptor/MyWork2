import { expect, test, type APIRequestContext } from '@playwright/test';
import type { StockCategory } from '$api/StockCategory';
import type { StockRack } from '$api/StockRack';
import { uniq } from './support/api';

async function category(request: APIRequestContext, name: string): Promise<StockCategory> {
	const made = await request.post('/api/v1/stock/categories', { data: { name, parent_id: null } });
	expect(made.ok(), await made.text()).toBe(true);
	return made.json();
}

test('Подкатегория сохраняется в карточке, родитель отбирает её в списке и на карте', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1440, height: 850 });
	const parent = await category(request, uniq('Ноутбуки'));
	const child = uniq('Матрицы');
	const name = uniq('Матрица');
	const code = 'M' + uniq().slice(-6).toUpperCase();
	const rackResponse = await request.post('/api/v1/stock/racks', {
		data: { code, label: uniq('Шкаф'), shelves: 1, cells_per_shelf: 2, service_point_id: null }
	});
	expect(rackResponse.ok(), await rackResponse.text()).toBe(true);
	const rack = (await rackResponse.json()) as StockRack;
	const other = await request.post('/api/v1/stock', {
		data: { name: name + '-2', quantity: 1, place: { rack_id: rack.id, shelf: 1, cell: 2 } }
	});
	expect(other.ok(), await other.text()).toBe(true);

	await page.goto('/stock');
	const branch = page.getByRole('button', { name: parent.name, exact: true });
	await branch.click();
	await page.getByRole('button', { name: `Действия с категорией ${parent.name}` }).click();
	await page.getByRole('menuitem', { name: 'Добавить подкатегорию' }).click();
	await page.getByRole('textbox', { name: 'Название' }).fill(child);
	await page.getByRole('button', { name: 'Создать', exact: true }).click();
	await expect(page.getByRole('button', { name: child, exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await page.getByRole('button', { name: 'Добавить позицию' }).click();
	const add = page.getByRole('dialog', { name: 'Новая позиция' });
	await expect(add.getByRole('button', { name: 'Категория' })).toContainText(child);
	await add.getByRole('combobox', { name: 'Наименование' }).fill(name);
	await add.getByRole('textbox', { name: 'Количество' }).fill('3');
	await add.getByRole('combobox', { name: 'Ячейка' }).fill(code + '-1');
	await page.getByRole('option', { name: code + '-1' }).click();
	await add.getByRole('button', { name: 'Добавить', exact: true }).click();
	const panel = page.getByRole('dialog', { name, exact: true });
	await expect(panel.getByRole('button', { name: 'Категория' })).toContainText(child);
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();

	await branch.click();
	await expect(page).toHaveURL(new RegExp(`[?&]category=${parent.id}(&|$)`));
	await page.reload();
	const grid = page.getByRole('grid', { name: 'Склад' });
	const row = grid.getByRole('gridcell', { name, exact: true });
	await expect(row).toBeVisible();
	await expect(grid.getByRole('gridcell', { name: name + '-2' })).toHaveCount(0);
	await page.getByRole('tab', { name: 'Карта' }).click();
	await expect(page.getByRole('button', { name: code + '-1, 1 позиция' })).toHaveAttribute(
		'data-found',
		''
	);
	await expect(page.getByRole('button', { name: code + '-2, 1 позиция' })).not.toHaveAttribute(
		'data-found',
		''
	);

	await page.getByRole('tab', { name: 'Список' }).click();
	await row.click();
	await panel.getByRole('button', { name: 'Категория' }).click();
	await page
		.getByRole('dialog', { name: 'Выбор категории' })
		.getByRole('button', { name: 'Без категории', exact: true })
		.click();
	await expect(panel.getByText('✓ Сохранено')).toBeVisible();
	await expect(panel.getByText(/Изменено: категория/)).toBeVisible();
	await expect(panel.getByText(`${code}-1 · 3 шт.`)).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toBeHidden();
	await expect(row).toHaveCount(0);
	await page.getByRole('searchbox', { name: 'Фильтр списка' }).fill(name);
	await page.getByRole('button', { name: 'Искать по всему складу' }).click();
	await expect(page.getByRole('searchbox', { name: 'Фильтр списка' })).toHaveValue(name);
	await expect(row).toBeVisible();
	await page.getByRole('button', { name: 'Без категории', exact: true }).click();
	await expect(row).toBeVisible();
});

test('На телефоне выбор категории закрывает дерево и оставляет нужные карточки', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	const branch = await category(request, uniq('Аккумуляторы'));
	const name = uniq('Аккумулятор');
	const result = await request.post('/api/v1/stock', {
		data: { name, category_id: branch.id, quantity: 2 }
	});
	expect(result.ok(), await result.text()).toBe(true);
	await page.goto('/stock');
	await page.getByRole('button', { name: 'Категории', exact: true }).click();
	const select = page.getByRole('button', { name: branch.name, exact: true });
	await select.click();
	await expect(select).toBeHidden();
	await expect(page.getByRole('listitem').filter({ hasText: name })).toBeVisible();
	await expect(page.getByRole('button', { name: 'Категории', exact: true })).toContainText(
		branch.name
	);
});

test('Возврат к удалённой ветке снимает устаревший фильтр', async ({ page, request }) => {
	await page.setViewportSize({ width: 1440, height: 850 });
	const branch = await category(request, uniq('Пустая'));
	await page.goto('/stock');
	await page.getByRole('button', { name: branch.name, exact: true }).click();
	await expect(page.getByText('В категории пока нет позиций')).toBeVisible();
	await page.getByRole('button', { name: `Действия с категорией ${branch.name}` }).click();
	await page.getByRole('menuitem', { name: 'Удалить', exact: true }).click();
	await page.getByRole('button', { name: 'Удалить', exact: true }).click();
	await expect(page.getByRole('button', { name: branch.name, exact: true })).toHaveCount(0);
	await page.goBack();
	await expect(page.getByRole('button', { name: 'Все позиции', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect(page).not.toHaveURL(/category=/);
});
