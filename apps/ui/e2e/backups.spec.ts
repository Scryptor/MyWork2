import { expect, test as base } from '@playwright/test';
import { ownOrigin } from './support/fresh';

// «Настройки → Резервные копии» on a server of its own per engine (the copies are the base's own): a copy is
// made, restoring is requested and cancelled, a copy is deleted.
const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('backups', browserName))
});

test.use({ screen: { width: 1280, height: 720 }, viewport: { width: 1280, height: 720 } });

test('makes_restores_and_deletes_a_copy', async ({ page }) => {
	await page.goto('/settings');
	await page.getByRole('link', { name: 'Резервные копии' }).click();
	await expect(page.getByRole('heading', { name: 'Резервные копии', level: 1 })).toBeVisible();
	// Пока очередь доходит до этого сценария, сервер уже может сделать ежедневную автокопию.
	const manual = page
		.getByRole('list', { name: 'Копии' })
		.getByRole('listitem')
		.filter({
			has: page.getByText('Вручную', { exact: true })
		});
	await expect(manual).toHaveCount(0);

	const include = page.getByRole('checkbox', { name: /Включить папки заказов/ });
	await expect(include).not.toBeChecked();
	await include.check();
	await page.getByRole('button', { name: 'Сделать копию сейчас' }).click();
	await expect(page.getByText('Копия сохранена')).toBeVisible();
	await expect(manual).toBeVisible();
	await expect(manual).toContainText('С папками заказов');
	await expect(include).not.toBeChecked();

	await manual.getByRole('button', { name: /^Восстановить копию от/ }).click();
	const dialog = page.getByRole('alertdialog');
	await expect(dialog.getByText('Восстановить данные из копии?')).toBeVisible();
	await dialog.getByRole('button', { name: 'Восстановить', exact: true }).click();
	await expect(dialog).toBeHidden();
	// The callout's own text: the closing dialog says «при следующем запуске» too.
	const pending = page.getByText(/^Данные заменятся копией от .* при следующем запуске программы/);
	await expect(pending).toBeVisible();
	await expect(
		page.getByText('Перезапустите сервер mw-server, чтобы восстановить данные.')
	).toBeVisible();

	await page.getByRole('button', { name: 'Отменить восстановление' }).click();
	await expect(pending).toHaveCount(0);

	await manual.getByRole('button', { name: /^Удалить копию от/ }).click();
	const confirm = page.getByRole('alertdialog');
	await confirm.getByRole('button', { name: 'Удалить', exact: true }).click();
	await expect(confirm).toBeHidden();
	await expect(page.getByRole('button', { name: 'Сделать копию сейчас' })).toBeVisible();
	await expect(manual).toHaveCount(0);
});
