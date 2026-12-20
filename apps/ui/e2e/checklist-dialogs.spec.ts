import { expect, test } from '@playwright/test';
import { createOrder, fetchOrder, tinyPng, uniq } from './support/api';

test('при приёме отказ от сохранения закрывает чек-лист и оставляет открытым новый заказ', async ({
	page
}) => {
	await page.goto('/orders');
	await expect(page.getByRole('heading', { name: 'Заказы', level: 1 })).toBeVisible();
	await page.keyboard.press('n');
	const intake = page.getByRole('dialog', { name: 'Новый заказ' });
	const type = intake.getByRole('combobox', { name: /^Тип устройства/ });
	await type.fill('Ноутбук');
	await type.press('Tab');
	const inspect = intake.getByRole('button', { name: 'Чек-лист', exact: true });
	await inspect.click();
	const wizard = page.getByRole('dialog', { name: 'Чек-лист устройства' });
	const power = wizard.getByRole('group', { name: 'Включение', exact: true });
	const defect = power.getByRole('button', { name: 'Дефект' });
	await defect.click();
	await power.getByRole('textbox').fill('Не горит индикатор');
	const close = wizard.getByRole('button', { name: 'Закрыть', exact: true });
	const warning = page.getByRole('alertdialog', { name: 'Оставить изменения без сохранения?' });
	await close.click();
	await warning.getByRole('button', { name: 'Отмена' }).click();
	await expect(defect).toHaveAttribute('aria-pressed', 'true');
	await expect(power.getByRole('textbox')).toHaveValue('Не горит индикатор');
	await close.click();
	await warning.getByRole('button', { name: 'Не сохранять' }).click();
	await expect(warning).toBeHidden();
	await expect(wizard).toBeHidden();
	await expect(type).toHaveValue('Ноутбук');
	await inspect.click();
	await expect(defect).toHaveAttribute('aria-pressed', 'false');
	await expect(power.getByRole('textbox')).toHaveCount(0);
});

test('«Назад» в настройках спрашивает о правке названия шаблона', async ({ page }) => {
	await page.goto('/settings/general');
	await page.getByRole('link', { name: 'Чек-листы', exact: true }).click();
	await page.getByRole('button', { name: 'Редактировать Ноутбук', exact: true }).click();
	const address = page.url();
	const name = page.getByRole('textbox', { name: 'Название шаблона' });
	const changed = uniq('Проверка').slice(0, 48);
	await name.fill(changed);
	await page.goBack();
	await page
		.getByRole('alertdialog', { name: 'Закрыть редактор шаблона?' })
		.getByRole('button', { name: 'Отмена' })
		.click();
	await expect(page).toHaveURL(address);
	await expect(name).toHaveValue(changed);
});

test('в настройках подтверждение закрытия доступно поверх редактора шаблона', async ({ page }) => {
	await page.goto('/settings/checklists');
	const original = page.getByRole('button', { name: 'Редактировать Ноутбук', exact: true });
	await original.click();
	const editor = page.getByRole('dialog', { name: 'Шаблон мастерской' });
	const name = editor.getByRole('textbox', { name: 'Название шаблона' });
	const changed = uniq('Проверка').slice(0, 48);
	await name.fill(changed);
	const close = editor.getByRole('button', { name: 'Закрыть', exact: true });
	const warning = page.getByRole('alertdialog', { name: 'Закрыть редактор шаблона?' });
	await close.click();
	await warning.getByRole('button', { name: 'Отмена' }).click();
	await expect(name).toHaveValue(changed);
	await close.click();
	await warning.getByRole('button', { name: 'Не сохранять' }).click();
	await expect(warning).toBeHidden();
	await expect(editor).toBeHidden();
	await original.click();
	await expect(name).toHaveValue('Ноутбук');
	await name.fill(changed);
	await editor.getByRole('button', { name: 'Отмена', exact: true }).click();
	await warning.getByRole('button', { name: 'Отмена' }).click();
	await expect(name).toHaveValue(changed);
	await editor.getByRole('button', { name: 'Восстановить стандартный' }).click();
	await page
		.getByRole('alertdialog', { name: 'Восстановить стандартный шаблон?' })
		.getByRole('button', { name: 'Восстановить' })
		.click();
	await expect(name).toHaveValue('Ноутбук');
	await page.keyboard.press('Escape');
	await expect(editor).toBeHidden();
	await expect(warning).toBeHidden();
});

for (const denied of [false, true]) {
	test(`фото дефекта ${denied ? 'при отказе в доступе' : 'без видеопотока'} можно загрузить только по явной команде`, async ({
		page,
		request
	}) => {
		await page.setViewportSize({ width: 390, height: 740 });
		await page.addInitScript((denied) => {
			Object.defineProperty(navigator, 'mediaDevices', {
				value: denied
					? {
							async getUserMedia() {
								throw new DOMException('Доступ запрещён', 'NotAllowedError');
							}
						}
					: undefined
			});
		}, denied);
		const order = await createOrder(request, { model: uniq('Камера') });
		await page.goto('/orders/' + order.id);
		await page.getByRole('button', { name: 'Чек-лист', exact: true }).click();
		const wizard = page.getByRole('dialog', { name: 'Чек-лист устройства' });
		await wizard.getByRole('button', { name: /Фото дефектов/ }).click();
		let choices = 0;
		page.on('filechooser', () => choices++);
		await wizard.getByRole('button', { name: 'Снять камерой' }).click();
		const camera = page.getByRole('dialog', { name: 'Камера' });
		await expect(camera.getByRole('alert')).toContainText(
			denied ? 'Нет доступа к камере' : 'Камера недоступна'
		);
		await expect(camera.getByRole('button', { name: 'Снять', exact: true })).toHaveCount(0);
		await expect(camera.getByRole('button', { name: 'Закрыть', exact: true })).toBeVisible();
		expect(choices).toBe(0);
		const choice = page.waitForEvent('filechooser');
		await camera.getByRole('button', { name: 'Загрузить фото' }).click();
		const picker = await choice;
		await expect(camera).toBeHidden();
		expect(await picker.element().getAttribute('capture')).toBeNull();
		await picker.setFiles({ name: 'chip.png', mimeType: 'image/png', buffer: tinyPng(1326) });
		const crop = page.getByRole('dialog', { name: 'Фото дефекта', exact: true });
		await expect(crop.getByRole('img', { name: 'Исходный снимок' })).toBeVisible();
		await crop.getByRole('textbox', { name: 'Описание дефекта' }).fill('Скол корпуса');
		await expect(crop.getByRole('button', { name: 'Применить' })).toBeEnabled();
		expect(choices).toBe(1);
	});
}

test('клавиши сохранения внутри камеры не закрывают чек-лист', async ({
	page,
	request,
	browserName
}) => {
	test.skip(browserName !== 'chromium', 'Поддельная камера работает в Chromium');
	const order = await createOrder(request, { model: uniq('Камера') });
	await page.goto('/orders/' + order.id);
	await page.getByRole('button', { name: 'Чек-лист', exact: true }).click();
	const wizard = page.getByRole('dialog', { name: 'Чек-лист устройства' });
	await wizard.getByRole('button', { name: /Фото дефектов/ }).click();
	await wizard.getByRole('button', { name: 'Снять камерой' }).click();
	const camera = page.getByRole('dialog', { name: 'Камера' });
	await expect(camera).toBeVisible();
	await page.keyboard.press('ControlOrMeta+Enter');
	await expect(camera).toBeVisible();
	await camera.getByRole('button', { name: 'Снять', exact: true }).click();
	const crop = page.getByRole('dialog', { name: 'Фото дефекта', exact: true });
	await crop.getByRole('textbox', { name: 'Описание дефекта' }).fill('Потёртость на боковой грани');
	await expect(crop.getByRole('button', { name: 'Применить' })).toBeEnabled();
	await page.keyboard.press('ControlOrMeta+Enter');
	await expect(crop).toBeHidden();
	await expect(wizard).toBeVisible();
	expect((await fetchOrder(request, order.id)).checklist).toBeNull();
	await page.keyboard.press('ControlOrMeta+Enter');
	await expect(wizard).toBeHidden();
	expect((await fetchOrder(request, order.id)).checklist?.photos[0]?.description).toBe(
		'Потёртость на боковой грани'
	);
});
