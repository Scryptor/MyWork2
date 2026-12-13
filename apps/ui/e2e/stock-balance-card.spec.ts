import { expect, test } from '@playwright/test';
import type { StockItem } from '$api/StockItem';
import { uniq } from './support/api';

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
	await add.getByRole('textbox', { name: 'Наименование' }).fill(name);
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
