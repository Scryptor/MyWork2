import type { IssueRequest } from '$api/IssueRequest';
import { expect, test } from '@playwright/test';
import {
	createOrder,
	fetchOrder,
	fetchPayments,
	patchOrder,
	uniq,
	warrantyIntake
} from './support/api';

test('возврат за первый ремонт из выданной гарантии закрывает расчёт, отмена возвращает выручку', async ({
	page,
	request
}) => {
	const source = await createOrder(request, {
		model: uniq('Телефон'),
		master: uniq('Мастер возврата'),
		prepayment: 100000,
		payment_method: 'card',
		warranty: '30 дней'
	});
	const ready = await patchOrder(request, source.id, {
		work_done: 'Восстановление ПО',
		final_price: 500000
	});
	await expect(
		await request.post(`/api/v1/orders/${source.id}/issue?version=${ready.version}`, {
			data: { expected_paid: 100000, payment: 400000, payment_method: 'cash' }
		})
	).toBeOK();
	const child = await warrantyIntake(request, source.id, uniq('Не загружается'));
	await expect(
		await request.post(`/api/v1/orders/${child.id}/warranty-decision?version=${child.version}`, {
			data: { state: 'covered', conclusion: 'Повторная неисправность' }
		})
	).toBeOK();
	const checked = await fetchOrder(request, child.id);
	await expect(
		await request.post(`/api/v1/orders/${child.id}/issue?version=${checked.version}`, {
			data: {
				expected_paid: 0,
				without_repair: {
					outcome: 'declined',
					diagnostic_price: 0,
					master_user_id: null,
					reason: 'Выдан без ремонта'
				}
			} satisfies IssueRequest
		})
	).toBeOK();
	await page.goto(`/orders/${child.id}`);
	const name = 'Вернуть деньги за предыдущий ремонт';
	await page.getByRole('button', { name }).click();
	const dialog = page.getByRole('dialog', { name });
	await expect(dialog).toContainText(`№ ${source.id}`);
	await expect(dialog).toContainText('Выручка после возврата — 0 ₽');
	await dialog.getByRole('textbox', { name: /Причина/ }).fill('Неисправность повторилась');
	await dialog.getByRole('button', { name: 'Вернуть деньги' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByText(/Возврат по заказу № .* записан/)).toBeVisible();
	const result = await fetchPayments(request, source.id);
	expect(result.paid).toBe(0);
	expect(result.settlement?.waiver).toBe(500000);
	expect(result.prepayment).toBe(0);
	expect((await fetchPayments(request, child.id)).payments).toHaveLength(0);
	await page.goto(`/cash?p=all&q=${source.id}`);
	const reverse = page
		.getByRole('row')
		.filter({
			has: page.getByRole('button', { name: `Заказ № ${source.id}`, exact: true })
		})
		.getByRole('button', { name: 'Отменить возврат' });
	await expect(reverse).toHaveCount(2);
	for (const left of [1, 0]) {
		await reverse.first().click();
		const cancel = page.getByRole('dialog', { name: 'Отменить возврат' });
		await expect(cancel).toContainText(/уступк/i);
		await cancel.getByRole('textbox', { name: /Причина/ }).fill('Ошибочная запись');
		await cancel.getByRole('button', { name: 'Отменить возврат' }).click();
		await expect(cancel).toBeHidden();
		await expect(reverse).toHaveCount(left);
	}
	const restored = await fetchPayments(request, source.id);
	expect(restored.paid).toBe(500000);
	expect(restored.settlement?.waiver).toBe(0);
});
