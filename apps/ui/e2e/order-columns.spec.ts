import { expect, test } from '@playwright/test';
import { createOrder, patchOrder, uniq } from './support/api';

test('выбор расходов, сохранение вида с фильтром и поиск по работе и комментарию', async ({
	page,
	request
}) => {
	const model = uniq('Колонки');
	const word = uniq('Работа');
	const note = uniq('Согласовано');
	const first = await createOrder(request, { model, internal_comment: note });
	await patchOrder(request, first.id, { work_done: word, final_price: 100000, discount: 30000 });
	const second = await createOrder(request, { model, internal_comment: note });
	await patchOrder(request, second.id, { extra_costs: 30000, final_price: 90000 });
	const third = await createOrder(request, { model, internal_comment: 'Уточнить стоимость' });
	await patchOrder(request, third.id, { work_done: word, extra_costs: 10000, final_price: 80000 });
	await page.goto('/orders?q=' + encodeURIComponent(model));
	const grid = page.getByRole('grid', { name: 'Заказы' });
	const rows = grid.getByRole('row').filter({ hasText: model });
	const firstNumber = rows.first().getByRole('gridcell', { name: String(first.id), exact: true });
	await expect(rows).toHaveCount(3);
	await grid.getByRole('button', { name: 'Колонки' }).click();
	const search = page.getByRole('searchbox', { name: 'Поиск по колонкам' });
	await expect(page.getByRole('checkbox', { name: 'Отметки', exact: true })).toBeChecked();
	await search.fill('расходы');
	const expenses = page.getByRole('checkbox', { name: 'Расходы сервиса', exact: true });
	await expect(expenses).not.toBeChecked();
	await expenses.check();
	await search.fill('выполненные');
	await page.getByRole('checkbox', { name: 'Выполненные работы', exact: true }).check();
	await page.keyboard.press('Escape');
	const amount = grid.getByRole('columnheader', { name: 'Сумма' }).getByRole('button');
	await amount.click();
	await expect(
		rows.first().getByRole('gridcell', { name: String(second.id), exact: true })
	).toBeVisible();
	await amount.click();
	await expect(firstNumber).toBeVisible();
	await expect(rows.first()).toContainText(word);
	const filters = page.getByRole('button', { name: /^Фильтры/ });
	await filters.click();
	const menu = page.getByRole('dialog', { name: 'Фильтры' });
	await menu.getByRole('checkbox', { name: /Расходы сервиса.*0/ }).check();
	await menu.getByRole('button', { name: 'Применить' }).click();
	await expect(rows).toHaveCount(1);
	await expect(rows.first().getByRole('gridcell', { name: /^0\s*₽$/ })).toBeVisible();
	await page.reload();
	await expect(rows).toHaveCount(1);
	await expect(rows.first()).toContainText(word);

	await filters.click();
	await menu.getByRole('button', { name: 'Сохранить вид…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Сохранить вид' });
	const viewName = 'Заказы без расходов';
	await dialog.getByRole('textbox', { name: 'Название' }).fill(viewName);
	await dialog.getByRole('button', { name: 'Сохранить' }).click();
	await expect(dialog).toBeHidden();
	const view = page
		.getByRole('navigation', { name: 'Разделы' })
		.getByRole('link', { name: viewName });
	await expect(view).toHaveAttribute('aria-current', 'page');
	await page.goto('/clients');
	await expect(view).not.toHaveAttribute('aria-current', 'page');
	await view.click();
	await expect(page).toHaveURL(/zero_expenses=1/);
	await expect(rows).toHaveCount(1);
	await expect(firstNumber).toBeVisible();
	await expect(rows.first().getByRole('gridcell', { name: /^0\s*₽$/ })).toBeVisible();
	await expect(rows.first()).toContainText(word);

	await page.getByRole('button', { name: /^Убрать «Расходы сервиса 0/ }).click();
	await expect(rows).toHaveCount(3);
	await page.getByRole('searchbox', { name: 'Фильтр списка' }).fill(word + ' ' + note);
	await expect(page).toHaveURL(new RegExp(encodeURIComponent(note)));
	await expect(rows).toHaveCount(1);
	await expect(firstNumber).toBeVisible();
	await expect(rows.first()).toContainText(word);
});
