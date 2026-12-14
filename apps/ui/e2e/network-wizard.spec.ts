import { expect, test } from '@playwright/test';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD } from './support/api';

test.use({ baseURL: 'http://127.0.0.1:4174', viewport: { width: 1024, height: 720 } });

test('мастер сети проверяет порт до запуска и принимает только цифры кода на рабочем месте', async ({
	page
}) => {
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await page.goto('/settings/general');
	await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await button('Войти').click();
	const network = page.getByRole('link', { name: 'Сеть', exact: true });
	await expect(network).toBeVisible();
	// Сеанс и права настоящие. Ответы настольного процесса и перезапуск заменены.
	await page.evaluate(() => {
		Object.defineProperty(window, '__TAURI_INTERNALS__', {
			configurable: true,
			value: {
				async invoke(
					name: string,
					args: {
						port?: number;
						pin?: string;
						address?: string;
						id?: string;
						request?: { host: number };
					}
				) {
					if (name === 'network_status') return { mode: 'local', addresses: ['192.168.10.2:8443'] };
					if (name === 'vps_status') return null;
					if (name === 'check_network_ports') return { host: 8444, phone: null };
					if (name === 'set_host' && args.port === 8444)
						return {
							mode: 'host',
							port: 8444,
							addresses: ['192.168.10.2:8444'],
							discoverable: true,
							code: 'ABCD'
						};
					if (name === 'start_desktop_pairing')
						return { id: 'test', pin: '001045', ttl_seconds: 90 };
					if (name === 'desktop_pairing_active') return true;
					if (name === 'cancel_desktop_pairing' && args.id === 'test') return;
					if (name === 'inspect_workshop' && args.address === 'https://192.168.10.2:8444')
						return {
							address: '192.168.10.2:8444',
							known: false,
							changed: false,
							vps: false,
							code: 'ABCD'
						};
					if (
						name === 'use_workshop' &&
						args.address === '192.168.10.2:8444' &&
						args.pin === '001045'
					)
						throw new Error('Для проверки нужен новый код');
					throw new Error('Неожиданный вызов Tauri ' + name);
				}
			}
		});
	});
	await network.click();
	await button('Другой компьютер').click();
	await button('Включить режим хоста').click();
	await expect(page.getByText(/8443.*8444/)).toBeVisible();
	await expect(button('Показать код')).toHaveCount(0);
	await button('Использовать предложенные порты').click();
	await button('Показать код').click();
	const pin = page.getByText('001–045', { exact: true });
	await expect(pin).toBeVisible();
	await button('К выбору задачи').click();
	await expect(pin).toHaveCount(0);
	// Второе рабочее место с локальной базой.
	await page.getByRole('link', { name: 'Общие', exact: true }).click();
	await network.click();
	await button('Этот компьютер').click();
	await page.getByLabel('Адрес сервера', { exact: true }).fill('https://192.168.10.2:8444');
	await button('Проверить адрес').click();
	const field = page.getByRole('textbox', { name: 'Код с главного компьютера' });
	await expect(page.getByText('___–___', { exact: true })).toBeVisible();
	await field.pressSequentially('001');
	await expect(page.getByText('–___', { exact: true })).toBeVisible();
	await expect(button('Подключиться')).toBeDisabled();
	await field.pressSequentially('045');
	await expect(field).toHaveValue('001–045');
	await field.press('Enter');
	await expect(page.getByText('Для проверки нужен новый код')).toBeVisible();
	await expect(field).toHaveValue('');
	await button('Помощь и журнал').click();
	const text = await page.getByLabel('Содержимое файла').inputValue();
	expect(text).toContain('предложена замена');
	expect(text).not.toMatch(/192\.168|001–?045|ABCD/);
});
