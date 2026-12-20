import { expect, test as base, type Page } from '@playwright/test';
import { createOrder, uniq } from './support/api';
import { ownOrigin, RESTART_PORTS } from './support/fresh';
import { startServer } from './support/restartable';

const test = base.extend({
	baseURL: async ({ browserName }, use) => use(ownOrigin('backups', browserName))
});

test.use({ screen: { width: 1280, height: 720 }, viewport: { width: 1280, height: 720 } });

function manualCopy(page: Page) {
	// Пока очередь доходит до этого сценария, сервер уже может сделать ежедневную автокопию.
	return page
		.getByRole('list', { name: 'Копии' })
		.getByRole('listitem')
		.filter({
			has: page.getByText('Вручную', { exact: true })
		});
}

async function requestRestore(page: Page) {
	await manualCopy(page)
		.getByRole('button', { name: /^Восстановить копию от/ })
		.click();
	const dialog = page.getByRole('alertdialog');
	await expect(dialog.getByText('Восстановить данные из копии?')).toBeVisible();
	await dialog.getByRole('button', { name: 'Восстановить', exact: true }).click();
	await expect(dialog).toBeHidden();
	const pending = page.getByText(/^Данные заменятся копией от .* при следующем запуске программы/);
	await expect(pending).toBeVisible();
	return pending;
}

test('копия создаётся, восстановление отменяется, копия удаляется', async ({ page }) => {
	await page.goto('/settings');
	await page.getByRole('link', { name: 'Резервные копии' }).click();
	await expect(page.getByRole('heading', { name: 'Резервные копии', level: 1 })).toBeVisible();
	const manual = manualCopy(page);
	await expect(manual).toHaveCount(0);

	const include = page.getByRole('checkbox', { name: /Включить папки заказов/ });
	await expect(include).not.toBeChecked();
	await include.check();
	await page.getByRole('button', { name: 'Сделать копию сейчас' }).click();
	await expect(page.getByText('Копия сохранена')).toBeVisible();
	await expect(manual).toBeVisible();
	await expect(manual).toContainText('С папками заказов');
	await expect(include).not.toBeChecked();

	const pending = await requestRestore(page);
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

const restartTest = test.extend<{ server: Awaited<ReturnType<typeof startServer>> }>({
	server: async ({ browserName }, use) => {
		if (browserName === 'firefox') throw new Error('Для Firefox не задан порт');
		const server = await startServer(RESTART_PORTS[browserName]);
		try {
			await use(server);
		} finally {
			await server.stop();
		}
	},
	baseURL: async ({ server }, use) => use(server.origin)
});

restartTest('после перезапуска возвращаются данные из копии', async ({ page, request, server }) => {
	const before = await createOrder(request, { model: uniq('До') });
	await page.goto('/settings/backups');
	await page.getByRole('button', { name: 'Сделать копию сейчас' }).click();
	await expect(page.getByText('Копия сохранена')).toBeVisible();
	const after = await createOrder(request, { model: uniq('После') });
	await requestRestore(page);
	await page.goto('about:blank');
	await server.restart();
	await page.goto('/settings/backups');
	await expect(page.getByText(/^Данные восстановлены из копии от /)).toBeVisible();
	await page.goto('/orders');
	const orders = page.getByRole('grid', { name: 'Заказы' });
	await expect(orders).toContainText(before.model);
	await expect(orders).not.toContainText(after.model);
	expect((await request.get(`/api/v1/orders/${after.id}`)).status()).toBe(404);
});
