import { expect } from '@playwright/test';
import { test } from './support/intake';
import { createOrder, patchOrder, uniq, issueOnCredit, warrantyIntake } from './support/api';

for (const quick of [false, true]) {
	test(`Два приёмщика · ${quick ? 'быстрый гарантийный приём' : 'приём из истории'} сохраняет жалобу и показывает заказ коллеги`, async ({
		page,
		request
	}) => {
		const order = await createOrder(request, {
			model: uniq('Одновременный'),
			master: 'Сидоров',
			warranty: '90 дней'
		});
		const first = await issueOnCredit(
			request,
			await patchOrder(request, order.id, { work_done: 'Замена дисплея', final_price: 500000 })
		);
		await page.goto(`/orders/${first.id}`);
		const card = page.getByRole('main');
		const form = page.getByRole('dialog', {
			name: quick ? `Приём заказа № ${first.id} по гарантии` : 'Новый заказ'
		});
		if (quick) {
			await card.getByRole('button', { name: 'Принять по гарантии…' }).click();
			await expect(form).toContainText(first.model);
		} else {
			await card.getByRole('button', { name: 'История устройства' }).click();
			await page
				.getByRole('dialog', { name: 'История устройства' })
				.getByRole('button', { name: 'Принять повторно' })
				.click();
			await form.getByRole('combobox', { name: 'Причина обращения' }).click();
			await page.getByRole('option', { name: 'Проверка гарантии' }).click();
			await expect(form.getByRole('combobox', { name: 'Исходный заказ' })).toContainText(
				'Замена дисплея'
			);
		}
		const complaint = form.getByRole('textbox', { name: quick ? /^Жалоба/ : /^Неисправность/ });
		await complaint.fill('Погас экран');
		const other = await warrantyIntake(request, first.id, 'Нет изображения');
		const url = quick ? '/warranty-case?' : '/api/v1/orders';
		const attempts: string[] = [];
		page.on('request', (r) => {
			if (r.method() === 'POST' && r.url().includes(url)) attempts.push(r.url());
		});
		const conflict = page.waitForResponse(
			(r) => r.request().method() === 'POST' && r.url().includes(url)
		);
		await form.getByRole('button', { name: /^Принять/ }).click();
		expect((await conflict).status()).toBe(409);
		if (!quick)
			await form.getByRole('button', { name: 'Обновить привязку' }).click({ timeout: 4000 });
		const confirm = form.getByRole('checkbox', {
			name: `Создать ещё один заказ, хотя № ${other.id} ещё открыт`
		});
		await expect(confirm).toBeVisible();
		await expect(confirm).not.toBeChecked();
		await expect(complaint).toHaveValue('Погас экран');
		await form.getByRole('button', { name: /^Принять/ }).click();
		await expect(form).toContainText('Подтвердите новый приём');
		expect(attempts).toHaveLength(1);
	});
}
