import { randomUUID } from 'node:crypto';
import { expect, test, type APIRequestContext } from '@playwright/test';
import type { StockItem } from '$api/StockItem';
import type { StockLoadPreview } from '$api/StockLoadPreview';
import type { StockOfferPage } from '$api/StockOfferPage';
import { uniq } from './support/api';

const search = '/api/v1/stock/catalog/search';

async function supplier(
	request: APIRequestContext,
	name: string,
	sku: string,
	model: string,
	price: string,
	item?: StockItem,
	count = 1
) {
	const options = { catalog: true, stock: !!item, supplier: uniq('Поставщик'), use_price: false };
	const row = {
		source_row: 1,
		name,
		sku,
		price,
		model,
		brand: 'Кит',
		color: 'Белый',
		choice: {
			offer: 'insert',
			stock: item ? { link: { id: item.id, version: item.version } } : 'skip',
			category: 'auto'
		}
	};
	const rows = Array.from({ length: count }, (_, index) => ({
		...row,
		source_row: index + 1,
		name: index ? name + ' · вариант ' + index : name,
		sku: index ? sku + '-' + index : sku
	}));
	const preview = await request.post('/api/v1/stock/load/preview', {
		data: { options, rows }
	});
	await expect(preview).toBeOK();
	const review: StockLoadPreview = await preview.json();
	expect(review.rows).toHaveLength(count);
	for (const reviewed of review.rows) expect(reviewed.token).toBeTruthy();
	const applied = await request.post('/api/v1/stock/load/apply', {
		data: {
			load_id: randomUUID(),
			request_key: randomUUID(),
			batch_no: 1,
			batch_count: 1,
			options,
			rows: rows.map((source, i) => ({
				row: { ...source, choice: review.rows[i]!.choice },
				token: review.rows[i]!.token
			}))
		}
	});
	await expect(applied).toBeOK();
}

test('Два поставщика ведут к одной карточке, после отвязки и новой связи поиск остаётся прежним', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	const model = uniq('A52');
	const root = uniq('Склад');
	const added = await request.post('/api/v1/stock', {
		data: { name: root, price: 220000, quantity: 3 }
	});
	await expect(added).toBeOK();
	const item: StockItem = await added.json();
	const first = 'Модуль ' + model,
		second = 'Дисплей ' + model;
	await supplier(request, first, 'D-040', model, '2380', item);
	await supplier(request, second, 'A52-O', model, '2290', item);
	await page.goto('/stock?q=' + encodeURIComponent(root));
	await page.getByRole('button', { name: 'Справочник', exact: true }).click();
	const sheet = page.getByRole('dialog', { name: 'Справочник наименований' });
	const query = sheet.getByRole('searchbox', { name: /Поиск/ });
	await query.fill(model);
	const open = sheet.getByRole('button', { name: 'Открыть арт. ' + item.id });
	await expect(open).toHaveCount(2);
	const panel = page.getByRole('dialog', { name: root, exact: true });
	await open.first().click();
	await expect(panel).toBeVisible();
	await panel.getByRole('button', { name: 'Закрыть', exact: true }).click();
	await expect(query).toHaveValue(model);
	await open.last().click();
	await panel.getByRole('button', { name: 'Поставщики' }).click();
	const block = panel.getByRole('region', { name: 'Поставщики' });
	await expect(block.getByText(first, { exact: true })).toBeVisible();
	await expect(block.getByText(second, { exact: true })).toBeVisible();
	const row = block.getByRole('article', { name: first });
	await row.getByRole('button', { name: 'Отвязать' }).click();
	const confirm = page.getByRole('alertdialog');
	await confirm.getByRole('button', { name: 'Отвязать' }).click();
	await expect(row).toHaveCount(0);
	await block.getByRole('button', { name: 'Связать предложение' }).click();
	const choose = page.getByRole('dialog', { name: 'Связать предложение', exact: true });
	await choose.getByRole('searchbox').fill(model);
	await choose.getByRole('button', { name: new RegExp(first) }).click();
	await expect(confirm).toContainText(root);
	await confirm.getByRole('button', { name: 'Связать' }).click();
	await expect(row).toBeVisible();
	await panel.getByRole('button', { name: 'Закрыть', exact: true }).click();
	await expect(query).toHaveValue(model);
	await sheet.getByRole('button', { name: 'Действия · ' + first }).click();
	await page.getByRole('menuitem', { name: 'Скрыть' }).click();
	await confirm.getByRole('button', { name: 'Скрыть' }).click();
	await expect(open).toHaveCount(1);
	await sheet.getByRole('combobox', { name: 'Связь' }).click();
	await page.getByRole('option', { name: 'Скрытые' }).click();
	await sheet.getByRole('button', { name: 'Действия · ' + first }).click();
	await page.getByRole('menuitem', { name: 'Вернуть' }).click();
	await confirm.getByRole('button', { name: 'Вернуть' }).click();
	await expect(sheet.getByText(first, { exact: true })).toHaveCount(0);
	await sheet.getByRole('button', { name: 'Закрыть', exact: true }).click();
	await expect(page.getByRole('searchbox', { name: 'Фильтр списка' })).toHaveValue(root);
	const saved = await request.get('/api/v1/stock/' + item.id);
	await expect(saved).toBeOK();
	expect(await saved.json()).toEqual(item);
	const links = await request.post(search, {
		data: { query: model, limit: 20, offset: 0, stock_item_id: item.id }
	});
	await expect(links).toBeOK();
	const result: StockOfferPage = await links.json();
	expect(result.items.map((o) => o.hidden)).toEqual([false, false]);
});

test('На телефоне подсказка сохраняет ручную цену, серия не наследует предложение', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await page.addInitScript(() =>
		localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.5 }))
	);
	const series = uniq('Перенос');
	await supplier(
		request,
		'Экран телефона с рамкой и шлейфом ' + series,
		'0101',
		series,
		'2380',
		undefined,
		21
	);
	const model = uniq('A52');
	const label = 'Модуль ' + model;
	await supplier(request, label, '0072', model, '2380');
	await page.goto('/stock');
	await page.getByRole('button', { name: 'Добавить позицию' }).click();
	const form = page.getByRole('dialog', { name: 'Новая позиция' });
	const price = form.getByRole('textbox', { name: 'Цена' });
	await price.fill('2200');
	const name = form.getByRole('combobox', { name: 'Наименование' });
	await name.fill(series);
	const options = page.getByRole('option', { name: /Экран телефона с рамкой/ });
	await expect(options).toHaveCount(20);
	const clipped = await options.evaluateAll((rows) =>
		rows.flatMap((option, index) => {
			const outer = option.getBoundingClientRect();
			const inner = option.querySelector('span')!.getBoundingClientRect();
			return inner.top < outer.top - 1 ||
				inner.bottom > outer.bottom + 1 ||
				option.scrollHeight > option.clientHeight + 1 ||
				option.scrollWidth > option.clientWidth + 1
				? [index]
				: [];
		})
	);
	expect(clipped).toEqual([]);
	await name.press('PageDown');
	await expect(options.nth(10)).toBeInViewport();
	await name.fill(model);
	await page.getByRole('option', { name: new RegExp(label) }).click();
	await expect(name).toHaveValue(label);
	await expect(price).toHaveValue(/^2\s?200$/);
	await expect(form.getByRole('button', { name: 'Взять цену' })).toBeVisible();
	await form.getByRole('button', { name: 'Сохранить и создать ещё' }).click();
	await expect(name).toBeFocused();
	await expect(form.getByRole('button', { name: 'Снять выбор' })).toHaveCount(0);
	const links = await request.post(search, { data: { query: model, limit: 20, offset: 0 } });
	await expect(links).toBeOK();
	const result: StockOfferPage = await links.json();
	expect(result.total).toBe(1);
	const link = result.items[0]!.link;
	if (link.kind !== 'live') throw new Error('После добавления нет связи с позицией');
	await expect(form.getByText('Добавлена позиция · арт. ' + link.id)).toBeVisible();
	await form.getByRole('button', { name: 'Отмена' }).click();
	const saved = await request.get('/api/v1/stock/' + link.id);
	await expect(saved).toBeOK();
	expect(await saved.json()).toMatchObject({
		name: label,
		brand: 'Кит',
		model,
		quantity: 0,
		price: 220000
	});
	expect(result.items[0]!.price).toBe(238000);
});

test('закрытие другой позиции не открывает покинутый справочник', async ({ page, request }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	const category = await request.post('/api/v1/stock/categories', {
		data: { name: uniq('Склад'), parent_id: null }
	});
	await expect(category).toBeOK();
	const category_id = (await category.json()).id;
	const code = 'G' + uniq().slice(-6).toUpperCase();
	const rack = await request.post('/api/v1/stock/racks', {
		data: { code, label: uniq('Шкаф'), shelves: 1, cells_per_shelf: 2, service_point_id: null }
	});
	await expect(rack).toBeOK();
	const model = uniq('Плата');
	const name = uniq('Модуль');
	const added = await request.post('/api/v1/stock', { data: { name, category_id, quantity: 1 } });
	await expect(added).toBeOK();
	const item: StockItem = await added.json();
	await supplier(request, 'Плата ' + model, 'Z-340', model, '350', item);
	const otherName = uniq('Дисплей');
	const other = await request.post('/api/v1/stock', {
		data: {
			name: otherName,
			category_id,
			quantity: 3,
			place: { rack_id: (await rack.json()).id, shelf: 1, cell: 1 }
		}
	});
	await expect(other).toBeOK();

	await page.goto('/stock');
	await page.getByRole('button', { name: 'Справочник', exact: true }).click();
	const catalog = page.getByRole('dialog', { name: 'Справочник наименований' });
	await catalog.getByRole('searchbox', { name: /Поиск/ }).fill(model);
	await catalog.getByRole('button', { name: 'Открыть арт. ' + item.id }).click();
	await page
		.getByRole('dialog', { name, exact: true })
		.getByRole('button', { name: 'Показать категорию на карте' })
		.click();
	await page.getByRole('button', { name: code + '-1, 1 позиция' }).click();
	await page
		.getByRole('dialog', { name: 'Ячейка ' + code + '-1' })
		.getByRole('button', { name: new RegExp(otherName) })
		.click();
	const panel = page.getByRole('dialog', { name: otherName, exact: true });
	await panel.getByRole('button', { name: 'Закрыть', exact: true }).click();
	await expect(panel).toBeHidden();
	await expect(catalog).toBeHidden();
	await expect(page.getByRole('grid', { name: 'Склад' })).toBeVisible();
});
