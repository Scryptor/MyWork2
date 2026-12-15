import { expect, test, type Page } from '@playwright/test';
import type { ServerInfo } from '$api/ServerInfo';
import type { UpdateStatus } from '../src/lib/platform/updates.js';
import { uniq } from './support/api';

test.use({ viewport: { width: 1280, height: 720 } });

/** Версию сервера берём из подключённой базы, меняем только состояние настольной программы. */
async function desktopVersion(page: Page, mode: UpdateStatus['mode'], version?: string) {
	const server: ServerInfo = await (await page.request.get('/api/v1/server-info')).json();
	const status: UpdateStatus = {
		current: version ?? server.version,
		mode,
		platform: 'linux',
		manual: null,
		installed: null,
		interrupted: null,
		history: []
	};
	await page.addInitScript((status) => {
		let first = true;
		Object.defineProperty(window, '__TAURI_INTERNALS__', {
			value: {
				async invoke(name: string) {
					if (name === 'update_status') {
						// Открытие настроек даёт новый объект с тем же номером и загруженной историей.
						const entry = { version: status.current, notes: '', url: '', size: null };
						const history = first ? [] : [entry];
						first = false;
						return { ...status, history };
					}
					if (name === 'check_update') throw new Error('Нет связи с сервисом обновлений');
					throw new Error('Неожиданный вызов Tauri ' + name);
				}
			}
		});
	}, status);
	return server.version;
}

test('если сервер новее, можно открыть обновления рабочего места даже без интернета', async ({
	page
}) => {
	const server = await desktopVersion(page, 'client', '0.0.1');
	await page.goto('/orders');
	const notice = page.getByRole('status', { name: 'Уведомления' });
	await expect(notice).toContainText('Обновите MyWork на этом компьютере');
	await expect(notice).toContainText('0.0.1');
	await expect(notice).toContainText(server);
	await notice.getByRole('button', { name: 'Открыть обновления' }).click();
	await expect(page.getByRole('heading', { name: 'О программе' })).toBeVisible();
	await expect(page.getByText('История обновлений')).toBeVisible();
	await expect(page.getByText('Нет связи с сервисом обновлений')).toBeVisible();
	await expect(notice).not.toContainText('Обновите MyWork');
});

test('если сервер старее, подсказывает обновить главный компьютер один раз за вход', async ({
	page
}) => {
	const server = await desktopVersion(page, 'client', '99.0.0');
	await page.goto('/orders');
	const notice = page.getByRole('status', { name: 'Уведомления' });
	await expect(notice).toContainText('Обновите MyWork на главном компьютере');
	await expect(notice).toContainText('администратору сервера');
	await expect(notice).toContainText('99.0.0');
	await expect(notice).toContainText(server);
	await expect(notice.getByRole('button', { name: 'Открыть обновления' })).toHaveCount(0);
	await notice.getByRole('button', { name: 'Понятно' }).click();
	await page.getByRole('link', { name: 'Настройки' }).click();
	await page.getByRole('link', { name: 'О программе' }).click();
	await expect(page.getByText('История обновлений')).toBeVisible();
	await expect(notice).not.toContainText('Обновите MyWork');
	await page.reload();
	await expect(notice).toContainText('Обновите MyWork на главном компьютере');
});

for (const mode of ['local', 'host', 'client'] as const) {
	test(`без удалённой базы или при совпадении версий нет предупреждения (${mode})`, async ({
		page
	}) => {
		await desktopVersion(page, mode, mode === 'client' ? undefined : '0.0.1');
		await page.goto('/settings/about');
		await expect(page.getByText('Нет связи с сервисом обновлений')).toBeVisible();
		await expect(page.getByRole('status', { name: 'Уведомления' })).not.toContainText(
			'Обновите MyWork'
		);
	});
}

test('обновление программы загружается в фоне, установка только после подтверждения', async ({
	page
}) => {
	await update(page, 'client');
});

test('хост предупреждает об отключении рабочих мест и обновляется после одного подтверждения', async ({
	page
}) => {
	await update(page, 'host');
});

async function update(page: Page, mode: 'client' | 'host') {
	const note = uniq('Печать');
	// В браузере заменяем только команды оболочки. Рабочее место использует обычный mw-server.
	await page.addInitScript(
		({ note, mode }) => {
			const release = {
				version: '0.1.1',
				notes: [
					'# MyWork 0.1.1',
					'- **' + note + '**. Новые наклейки для заказов.',
					'> Проверьте размер бумаги.',
					'## Настройка наклеек',
					'Выберите размер в настройках принтера.',
					'## Как обновиться',
					'Скачайте установщик.'
				].join('\n'),
				url: 'https://github.com/Scryptor/MyWork2/releases/tag/v0.1.1',
				size: 8192
			};
			Object.defineProperty(window, '__TAURI_INTERNALS__', {
				configurable: true,
				value: {
					async invoke(name: string, args?: { mode?: string }) {
						const installed = sessionStorage.getItem('test-installed') === 'yes';
						if (name === 'update_status') {
							return {
								current: installed ? release.version : '0.1.0',
								installed: installed ? release : null,
								history: installed ? [release] : [],
								mode,
								manual: null,
								platform: 'linux'
							};
						}
						if (name === 'check_update') return installed ? null : release;
						if (name === 'download_update') return;
						if (name === 'install_update') {
							if (args?.mode !== mode) throw new Error('Не подтверждён режим установки');
							sessionStorage.setItem('test-installed', 'yes');
							return;
						}
						throw new Error('Неожиданный вызов Tauri ' + name);
					}
				}
			});
		},
		{ note, mode }
	);
	await page.goto('/orders');
	const notice = page.getByRole('status', { name: 'Уведомления' });
	if (mode === 'client') {
		// Вышел новый выпуск, но рабочее место уже получило приглашение обновиться.
		await expect(page.getByRole('link', { name: /Настройки.*1/ })).toBeVisible();
		await expect(notice.getByRole('button', { name: 'Подробнее' })).toHaveCount(0);
		await notice.getByRole('button', { name: 'Открыть обновления' }).click();
	} else {
		await expect(notice.getByRole('button', { name: 'Позже' })).toBeVisible();
		await notice.getByRole('button', { name: 'Подробнее' }).click();
	}
	await expect(page.getByRole('heading', { name: 'О программе' })).toBeVisible();
	await expect(page.getByText(note, { exact: true })).toBeVisible();
	await expect(page.getByText('Проверьте размер бумаги.')).toBeVisible();
	await expect(page.getByText('Настройка наклеек')).toHaveCount(0);
	const install = page.getByRole('button', { name: 'Установить обновление' });
	await install.click();
	const confirm = page.getByRole('alertdialog');
	if (mode === 'host') {
		await expect(confirm).toContainText('подключённых устройствах');
		await expect(confirm).toContainText('резервную копию');
		await expect(confirm).toContainText('хост включится автоматически');
	} else await expect(confirm).toContainText('только программа');
	await confirm.getByRole('button', { name: 'Отмена' }).click();
	await expect(confirm).toHaveCount(0);
	expect(await page.evaluate(() => sessionStorage.getItem('test-installed'))).toBeNull();
	await install.click();
	await confirm.getByRole('button', { name: 'Установить и перезапустить' }).click();
	await expect
		.poll(() => page.evaluate(() => sessionStorage.getItem('test-installed')))
		.toBe('yes');
	await page.reload();
	const result = page.getByRole('dialog', { name: /MyWork обновлён до 0.1.1/ });
	await expect(result.getByText(note, { exact: true })).toBeVisible();
	await expect(result.getByText('Проверьте размер бумаги.')).toBeVisible();
	await expect(result.getByText('Настройка наклеек')).toHaveCount(0);
	await result.getByText('Все изменения').click();
	await expect(result.getByRole('heading', { name: 'Настройка наклеек' })).toBeVisible();
	await expect(result).not.toContainText('Скачайте установщик');
	await result.getByRole('button', { name: 'Понятно' }).click();
	await expect(result).toHaveCount(0);
	await page.getByText('История обновлений').click();
	await page.getByText('MyWork 0.1.1', { exact: true }).click();
	await expect(page.getByRole('heading', { name: 'Настройка наклеек' })).toBeVisible();
}
