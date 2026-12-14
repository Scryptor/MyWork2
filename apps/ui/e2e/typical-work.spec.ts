import { expect, test } from '@playwright/test';
import { createOrder, fetchOrder, statusId, uniq } from './support/api';

test('типовые работы сохраняются в ремонте, дополняются в панели и попадают в выдачу', async ({
	page,
	request
}) => {
	const status = await statusId(request, 'Принят в работу');
	const { id, model } = await createOrder(request, { model: uniq('Ремонт'), status_id: status });
	await page.goto(`/orders/${id}`);
	const card = page.getByRole('main');
	const work = card.getByRole('textbox', { name: 'Выполненные работы' });
	await expect(work).toBeVisible();
	await page.keyboard.press('Alt+Digit2');
	await expect(work).toBeFocused();
	await work.fill('Осмотр платы');
	await card.getByRole('button', { name: 'Типовые работы' }).click();
	const choices = page.getByRole('dialog', { name: 'Типовые работы' });
	await choices.getByRole('button', { name: 'Диагностика', exact: true }).click();
	const search = choices.getByRole('searchbox', { name: 'Найти работу' });
	await search.fill('разъем');
	await choices.getByRole('button', { name: 'Замена разъёма зарядки' }).click();
	await page.keyboard.press('Escape');
	await expect(choices).toBeHidden();
	const completed = 'Осмотр платы\nДиагностика\nЗамена разъёма зарядки';
	await expect(work).toHaveValue(completed);
	await expect.poll(async () => (await fetchOrder(request, id)).work_done).toBe(completed);

	await page.goto(`/orders?q=${encodeURIComponent(model)}&chips=all`);
	await page.getByRole('gridcell', { name: String(id), exact: true }).click();
	const panel = page.getByRole('dialog', { name: new RegExp(`^№ ${id}(?!\\d)`) });
	await expect(panel.getByRole('textbox', { name: 'Выполненные работы' })).toHaveValue(completed);
	await panel.getByRole('button', { name: 'Типовые работы' }).click();
	await expect(choices.getByRole('button', { name: 'Диагностика', exact: true })).toBeDisabled();
	await choices.getByRole('button', { name: 'Чистка', exact: true }).click();
	await page.keyboard.press('Escape');
	await panel.getByRole('button', { name: /^Выдать/ }).click();
	const issue = page.getByRole('dialog', { name: `Выдача заказа № ${id}` });
	const result = completed + '\nЧистка';
	await expect(issue.getByRole('textbox', { name: /^Выполненные работы/ })).toHaveValue(result);
	await expect.poll(async () => (await fetchOrder(request, id)).work_done).toBe(result);
	expect((await fetchOrder(request, id)).status_id).toBe(status);
});
