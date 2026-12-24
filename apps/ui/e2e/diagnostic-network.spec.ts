import { expect, test } from '@playwright/test';
import { readLink } from './support/mobile';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD } from './support/api';

test.use({ baseURL: 'http://127.0.0.1:4174', viewport: { width: 1024, height: 720 } });

test('настройки диагностики показывают действующую ссылку до подтверждения хоста', async ({
	page
}) => {
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await page.addInitScript(() =>
		localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale: 1.25 }))
	);
	await page.goto('/settings/general');
	await page.getByLabel('Логин').fill(E2E_ADMIN_LOGIN);
	await page.getByLabel('Пароль').fill(E2E_ADMIN_PASSWORD);
	await button('Войти').click();
	const network = page.getByRole('link', { name: 'Сеть', exact: true });
	await expect(network).toBeVisible();

	// Настоящие сеанс и интерфейс. Заменяем только команды настольного процесса.
	await page.evaluate(() => {
		const adapter = {
			ip: '192.168.248.19',
			mask: '255.255.255.0',
			interface_id: Array(32).fill(1)
		};
		let state = {
			adapters: [adapter],
			config: { adapter, port: 37410, share: true, receive: true },
			receive_address: adapter.ip + ':8443',
			page_url: 'http://' + adapter.ip + ':37410/',
			fingerprint: '1234ABCD5678CDEF'.repeat(4),
			code: '1234 ABCD 5678 CDEF',
			package: { version: '0.2.0', sha256: 'cde3'.repeat(16), size: 41329608, signed: false },
			problem: null,
			package_problem: null
		};
		Object.defineProperty(window, '__TAURI_INTERNALS__', {
			configurable: true,
			value: {
				async invoke(name: string, args: { token?: string; config?: typeof state.config }) {
					if (name === 'network_status')
						return {
							mode: 'host',
							port: 8443,
							addresses: [state.receive_address],
							code: state.code,
							discoverable: true
						};
					if (name === 'vps_status') return null;
					if (name === 'diagnostics_status' && args.token) return state;
					if (name === 'update_diagnostics_kit') return state.package;
					if (name === 'configure_diagnostics' && args.token && args.config) {
						if (args.config.port === 8443)
							throw new Error('Порт 8443 занят. Попробуйте порт 37411.');
						// Каждый результат IPC приходит отдельным объектом.
						state = {
							...state,
							config: args.config,
							page_url: 'http://' + adapter.ip + ':' + args.config.port + '/'
						};
						return state;
					}
					throw new Error('Неожиданная команда ' + name);
				}
			}
		});
	});
	await network.click();
	await button('Диагностика ПК').click();
	const active = page.getByText('http://192.168.248.19:37410/', { exact: true });
	await expect(active).toBeVisible();
	const qr = page.getByRole('img', { name: /QR-код страницы скачивания/ });
	expect((await readLink(qr)).href).toBe('http://192.168.248.19:37410/');
	await button('Проверить обновления').click();
	await expect(page.getByText(/актуальная версия/i)).toBeVisible();
	await expect(page.getByText('1234 ABCD 5678 CDEF', { exact: true })).toBeVisible();
	await expect(page.getByText(/41,3 МБ/)).toBeVisible();
	const area = page.getByRole('region', { name: 'Диагностика ПК' });
	const fits = () =>
		area.evaluate(
			(e) =>
				e.scrollWidth <= e.clientWidth + 1 &&
				e.getBoundingClientRect().right <= document.documentElement.clientWidth + 1
		);
	expect(await fits()).toBe(true);
	await page.setViewportSize({ width: 1024, height: 1280 });
	await area.screenshot({ path: test.info().outputPath('diagnostics-settings.png'), scale: 'css' });
	await page.setViewportSize({ width: 1024, height: 720 });
	const field = page.getByRole('textbox', { name: 'Порт страницы' });
	await field.fill('8443');
	await button('Применить настройки').click();
	await expect(page.getByText(/Попробуйте порт 37411/)).toBeVisible();
	await expect(active).toBeVisible();
	await field.fill('37411');
	await button('Применить настройки').click();
	await expect(page.getByText('http://192.168.248.19:37411/', { exact: true })).toBeVisible();
	await expect(active).toHaveCount(0);
	expect((await readLink(qr)).href).toBe('http://192.168.248.19:37411/');
	await expect(button('Применить настройки')).toBeDisabled();
	await expect(page.getByText('Настройки применены')).toBeVisible();
	await field.fill('37412');
	await expect(page.getByText('Настройки применены')).toHaveCount(0);
	await expect(page.getByText('http://192.168.248.19:37411/', { exact: true })).toBeVisible();
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(area).toBeVisible();
	await expect.poll(fits).toBe(true);
	await expect(page.getByText('Маска сети 255.255.255.0', { exact: true })).toBeVisible();
	const code = page.getByText('1234 ABCD 5678 CDEF', { exact: true });
	expect(
		await code.evaluate(
			(item) => item.clientHeight <= parseFloat(getComputedStyle(item).lineHeight) + 1
		)
	).toBe(true);
	await page.setViewportSize({ width: 390, height: 2010 });
	await area.screenshot({
		path: test.info().outputPath('diagnostics-settings-small.png'),
		scale: 'css'
	});
});
