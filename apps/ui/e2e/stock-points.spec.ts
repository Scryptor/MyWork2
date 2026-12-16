import { expect, test } from '@playwright/test';
import type { ServicePoint } from '$api/ServicePoint';
import type { StockItem } from '$api/StockItem';
import type { StockRack } from '$api/StockRack';
import { uniq } from './support/api';

test('Карта переключает мастерские туда и обратно с теми же фильтрами', async ({
	page,
	request
}) => {
	async function createPoint(prefix: string): Promise<ServicePoint> {
		const response = await request.post('/api/v1/service-points', { data: { name: uniq(prefix) } });
		await expect(response).toBeOK();
		return response.json();
	}
	async function createRack(point: ServicePoint | null): Promise<StockRack> {
		const code = 'P' + uniq().slice(-6).toUpperCase();
		const response = await request.post('/api/v1/stock/racks', {
			data: { code, label: '', shelves: 1, cells_per_shelf: 2, service_point_id: point?.id ?? null }
		});
		await expect(response).toBeOK();
		return response.json();
	}
	const center = await createPoint('Центр');
	const north = await createPoint('Север');
	const empty = await createPoint('Юг');
	const first = await createRack(center);
	const second = await createRack(north);
	const unassigned = await createRack(null);
	const name = uniq('Плата');
	const item = await request.post('/api/v1/stock', {
		data: {
			name,
			quantity: 1,
			restock_threshold: 2,
			place: { rack_id: first.id, shelf: 1, cell: 1 }
		}
	});
	await expect(item).toBeOK();

	const choice = page.getByRole('combobox', { name: 'Точка обслуживания', exact: true });
	const points = page.getByRole('radiogroup', { name: 'Точка обслуживания' });
	const button = (label: string) => points.getByRole('radio', { name: label });
	const rack = (r: StockRack) => page.getByRole('group', { name: `Ячейки шкафа ${r.code}` });
	async function checkPoint(point: ServicePoint | null, visible: StockRack) {
		const label = point?.name ?? 'Без точки';
		await expect(choice).toContainText(label);
		await expect(rack(visible)).toBeVisible();
		await expect(button(label)).toBeChecked();
		expect(Object.fromEntries(new URL(page.url()).searchParams)).toMatchObject({
			view: 'map',
			point: String(point?.id ?? 'none'),
			q: name,
			category: 'none',
			restock: '1'
		});
	}

	await page.goto('/stock?category=none&restock=1&q=' + encodeURIComponent(name));
	await page.getByRole('tab', { name: 'Карта' }).click();
	await expect(choice).toContainText('Все точки');
	await expect(button(center.name)).toBeChecked();
	await expect(page.getByText('Найдено ячеек во всех точках · 1')).toBeVisible();
	await button(north.name).click();
	await checkPoint(north, second);
	await expect(rack(first)).toBeHidden();
	await expect(page.getByText('Найдено ячеек · 0')).toBeVisible();
	await button(center.name).click();
	await checkPoint(center, first);
	await expect(rack(second)).toBeHidden();
	await expect(page.getByText('Найдено ячеек · 1')).toBeVisible();
	await page.reload();
	await checkPoint(center, first);

	await choice.click();
	await page.getByRole('option', { name: empty.name, exact: true }).click();
	await expect(page.getByText('На этой точке шкафов нет')).toBeVisible();
	await expect(points.getByRole('radio', { checked: true })).toHaveCount(0);
	await button('Без точки').click();
	await checkPoint(null, unassigned);
	await button(north.name).click();
	await checkPoint(north, second);
});

test('Точка без карты, массовое назначение и возврат из карты в список', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1366, height: 850 });
	const create = await request.post('/api/v1/service-points', {
		data: { name: uniq('Мастерская') }
	});
	expect(create.ok(), await create.text()).toBe(true);
	const point: ServicePoint = await create.json();
	const group = uniq('Матрица');
	const names = [group + ' 14', group + ' 17', group + ' 20'];
	const created: StockItem[] = [];
	for (const name of names) {
		const response = await request.post('/api/v1/stock', { data: { name, quantity: 3 } });
		expect(response.ok(), await response.text()).toBe(true);
		created.push(await response.json());
	}
	await page.goto('/stock?q=' + encodeURIComponent(group));
	const choice = page.getByRole('combobox', { name: 'Точка обслуживания', exact: true });
	await choice.click();
	await page.getByRole('option', { name: 'Без точки', exact: true }).click();
	await expect(page).toHaveURL(/[?&]point=none/);
	await page.getByRole('button', { name: 'Указать точку', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Указать точку хранения' });
	const destination = dialog.getByRole('combobox', { name: 'Куда назначить' });
	if (!(await destination.textContent())?.includes(point.name)) {
		await destination.click();
		await page.getByRole('option', { name: point.name, exact: true }).click();
	}
	for (const name of names.slice(0, 2))
		await dialog.getByRole('checkbox', { name: new RegExp(name) }).check();
	await dialog.getByRole('button', { name: 'Назначить 6 шт.' }).click();
	await expect(dialog).toBeHidden();
	const grid = page.getByRole('grid', { name: 'Склад' });
	await expect(grid.getByText(names[2]!, { exact: true })).toBeVisible();
	await expect(grid.getByText(names[0]!, { exact: true })).toHaveCount(0);
	await choice.click();
	await page.getByRole('option', { name: point.name, exact: true }).click();
	await expect(page).toHaveURL(new RegExp('[?&]point=' + point.id + '(&|$)'));
	await expect(grid.getByText('Без ячейки', { exact: true })).toHaveCount(2);
	await expect(grid.getByText(names[2]!, { exact: true })).toHaveCount(0);
	await page.getByRole('tab', { name: 'Карта' }).click();
	await expect(choice).toContainText(point.name);
	await expect(page.getByText('На этой точке шкафов нет')).toBeVisible();
	await page.getByRole('button', { name: /Без ячейки.*2/ }).click();
	await expect(page.getByRole('tab', { name: 'Список' })).toHaveAttribute('aria-selected', 'true');
	await page.reload();
	await expect(choice).toContainText(point.name);
	await expect(grid.getByText(names[0]!, { exact: true })).toBeVisible();
	await expect(grid.getByText(names[1]!, { exact: true })).toBeVisible();
	const stock = await request.get('/api/v1/stock/' + created[0]!.id);
	expect(await stock.json()).toMatchObject({
		quantity: 3,
		balances: expect.arrayContaining([
			expect.objectContaining({ service_point_id: point.id, quantity: 3, unplaced: 3 })
		])
	});
});

test('На телефоне выбранная точка показывает собственный остаток и свой порог покупки', async ({
	page,
	request
}) => {
	const create = await request.post('/api/v1/service-points', { data: { name: uniq('Филиал') } });
	expect(create.ok(), await create.text()).toBe(true);
	const point: ServicePoint = await create.json();
	const name = uniq('Память');
	const add = await request.post('/api/v1/stock', {
		data: { name, quantity: 7, restock_threshold: 0 }
	});
	expect(add.ok(), await add.text()).toBe(true);
	const item: StockItem = await add.json();
	const transfer = await request.post(`/api/v1/stock/${item.id}/transfer`, {
		data: { from: 0, to: point.id, version: item.version, quantity: 2 }
	});
	expect(transfer.ok(), await transfer.text()).toBe(true);
	const next: StockItem = await transfer.json();
	const update = await request.put(`/api/v1/stock/${item.id}/balance`, {
		data: { version: next.version, service_point_id: point.id, quantity: 2, restock_threshold: 3 }
	});
	expect(update.ok(), await update.text()).toBe(true);
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/stock?q=' + encodeURIComponent(name));
	const card = page.getByRole('listitem').filter({ hasText: name });
	await expect(card).toContainText('7 шт.');
	await expect(card).not.toContainText('Докупить');
	await page.getByRole('combobox', { name: 'Точка обслуживания', exact: true }).click();
	await page.getByRole('option', { name: point.name, exact: true }).click();
	await page.getByRole('button', { name: 'Докупить', exact: true }).click();
	await expect(card).toContainText('2 шт. из 7');
	await expect(card).toContainText('Без ячейки');
	await expect(card).toContainText('Докупить');
	await page.getByRole('button', { name: 'Добавить позицию' }).click();
	const dialog = page.getByRole('dialog', { name: 'Новая позиция' });
	await expect(dialog.getByRole('combobox', { name: 'Точка', exact: true })).toContainText(
		point.name
	);
});
