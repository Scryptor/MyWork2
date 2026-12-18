import { readFile } from 'node:fs/promises';
import { expect, test } from '@playwright/test';
import { E2E_ADMIN_LOGIN, E2E_ADMIN_PASSWORD } from './support/api';

test.use({ baseURL: 'http://127.0.0.1:4174', viewport: { width: 1024, height: 720 } });

test.beforeEach(async ({ page }) => {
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
	// Сеанс и права настоящие. Ответы настольного процесса и перезапуск заменены.
	await page.evaluate(() => {
		Object.defineProperty(window, '__TAURI_INTERNALS__', {
			configurable: true,
			value: {
				async invoke(
					name: string,
					args: {
						port?: number;
						supportId?: string;
						target?: { ip: string };
						operationId?: string;
						pin?: string;
						address?: string;
						id?: string;
						request?: { host: number; phone?: { port: number } };
						http?: { ip: string; port: number; photos_only: boolean };
					}
				) {
					if (name === 'network_status') return { mode: 'local', addresses: ['192.168.10.2:8443'] };
					if (name === 'vps_status') return null;
					const ip = '192.168.10.15';
					if (name === 'vps_probe' && args.target?.ip === ip)
						return { operation_id: 'test', known: false, fingerprint: 'SHA256:' + 'x'.repeat(64) };
					if (name === 'vps_check' && args.operationId === 'test')
						return {
							system: 'Ubuntu 24.04',
							free_bytes: 2e10,
							transfer_bytes: 4e9,
							remembered: false,
							support_id: args.supportId,
							review_id: 'a'.repeat(32),
							actions: ['install', 'publish'],
							inspection: {
								version: 1,
								docker: 'compatible',
								engine_version: '28.4.0',
								compose_version: '2.40.2',
								proxy: 'none',
								services: [
									{ port: 80, name: 'caddy' },
									{ port: 443, name: 'caddy' },
									{ port: 8443, name: null }
								],
								services_status: 'checked',
								checked_at: 1700000000,
								addresses_known: true,
								addresses: [{ address: ip, network: '192.168.10.0/24' }],
								http_port: 8080,
								https_port: 18443,
								running: 3,
								stopped: 2,
								ufw: 'inactive'
							}
						};
					if (name === 'vps_cancel') return null;
					if (name === 'vps_install') throw new Error('Без согласия');
					if (name === 'check_network_ports' && args.request?.phone)
						return { host: 8443, phone: args.request.phone.port };
					if (
						name === 'set_host' &&
						args.port === 8443 &&
						args.http?.ip === '192.168.10.2' &&
						!args.http.photos_only
					)
						return {
							mode: 'host',
							port: 8443,
							addresses: ['192.168.10.2:8443'],
							http: args.http,
							code: 'ABCD'
						};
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
});

test('телефон без сертификата подключается только после отдельного шага с IP и разрешения входа', async ({
	page
}) => {
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await button('Телефон').click();
	await button('Войти на телефоне').click();
	await expect(button('С шифрованием')).toBeVisible();
	await expect(button('Параметры подключения')).toHaveCount(0);
	await button('Без установки сертификата').click();
	await expect(page.getByText('192.168.10.2', { exact: true })).toBeVisible();
	await expect(page.getByRole('checkbox', { name: /Разрешить вход/ })).toHaveCount(0);
	await button('Далее').click();
	const consent = page.getByRole('checkbox', { name: /Разрешить вход/ });
	await expect(button('Включить режим хоста')).toBeDisabled();
	await consent.check();
	await button('Назад').click();
	await button('Далее').click();
	await expect(consent).not.toBeChecked();
	await consent.check();
	await button('Включить режим хоста').click();
	await expect(page.getByText('http://192.168.10.2', { exact: true })).toBeVisible();
	await expect(button('Подключить телефон')).toBeVisible();
	await expect(page.getByRole('dialog')).toHaveCount(0);
});

test('мастер сети проверяет порт до запуска и принимает только цифры кода на рабочем месте', async ({
	page
}) => {
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	const network = page.getByRole('link', { name: 'Сеть', exact: true });
	await button('Другой компьютер').click();
	await button('Включить режим хоста').click();
	await expect(page.getByText(/8443.*8444/)).toBeVisible();
	await expect(button('Показать код')).toHaveCount(0);
	await button('Использовать предложенные порты').click();
	await expect(button('Показать код')).toHaveCount(0);
	await button('Далее').click();
	await button('Показать код').click();
	const pin = page.getByText('001–045', { exact: true });
	await expect(pin).toBeVisible();
	await button('К выбору задачи').click();
	await expect(pin).toHaveCount(0);
	// Второе рабочее место с локальной базой.
	await page.getByRole('link', { name: 'Общие', exact: true }).click();
	await network.click();
	await button('Этот компьютер').click();
	await button('Вставить ссылку или IP-адрес').click();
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
	await expect(button('Сохранить журнал (.txt)')).toBeEnabled();
	const text = await page.getByLabel('Содержимое файла').inputValue();
	expect(text).toContain('192.168.10.2:8444');
	expect(text).toContain('Для проверки нужен новый код');
	const downloading = page.waitForEvent('download');
	await button('Сохранить журнал (.txt)').click();
	expect(await readFile(await (await downloading).path(), 'utf8')).toBe(text);
	expect(text).not.toMatch(/001–?045|ABCD/);
});

test('ключ подтверждает SSH, отдельный пароль для возврата запоминается только с согласия', async ({
	page
}) => {
	await page.evaluate(() => {
		const bridge = (
			window as unknown as {
				__TAURI_INTERNALS__: {
					invoke: (name: string, args: Record<string, unknown>) => Promise<unknown>;
				};
			}
		).__TAURI_INTERNALS__;
		const invoke = bridge.invoke;
		bridge.invoke = async (name, args) => {
			if (name === 'vps_choose_key') return 'example_key';
			if (name !== 'vps_check') return invoke(name, args);
			if ((args.credential as { method: string }).method !== 'key_file')
				throw new Error('key_invalid');
			if (!args.sudoPassword && !args.rememberSudo) throw new Error('sudo_required');
			if (args.sudoPassword !== 'example' || !args.rememberSudo || !args.remember)
				throw new Error('sudo_denied');
			return { ...((await invoke(name, args)) as object), remembered: true };
		};
	});
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await button('Свой сервер (VPS)').click();
	await button('Перенести на свой сервер').click();
	await page.setViewportSize({ width: 480, height: 630 });
	await page.getByLabel('IP сервера').fill('192.168.10.15');
	await button('Далее').click();
	await page.getByLabel('Логин SSH').fill('example');
	await page.getByRole('radio', { name: 'SSH-ключ' }).click();
	await expect(page.getByText(/сервер может запросить пароль sudo/)).toBeVisible();
	await button('Проверить адрес').click();
	await button('Выбрать SSH-ключ').click();
	await expect(page.getByText('example_key')).toBeVisible();
	await expect(page.getByLabel('Пароль sudo', { exact: true })).toHaveCount(0);
	await button('Отпечаток совпадает').click();
	await page.getByLabel('Пароль sudo', { exact: true }).fill('example');
	const consent = page.getByRole('checkbox', { name: /Запомнить пароль sudo/ });
	await expect(consent).not.toBeChecked();
	await consent.focus();
	await page.keyboard.press('Space');
	await expect(consent).toBeChecked();
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
		true
	);
	await button('Проверить снова').click();
	await expect(button('Перенести и подключиться')).toBeEnabled();
	await button('Отмена').click();
	await expect(button('Перенести на свой сервер')).toBeVisible();
});

test('на узком экране при 125% можно с клавиатуры выбрать порт рядом с Caddy и передумать', async ({
	page
}) => {
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await button('Свой сервер (VPS)').click();
	await button('Перенести на свой сервер').click();
	await page.setViewportSize({ width: 480, height: 630 });
	await page.getByLabel('IP сервера').fill('192.168.10.15');
	await button('Далее').click();
	await page.getByLabel('Логин SSH').fill('test'.repeat(20));
	await page.getByLabel('Пароль SSH', { exact: true }).fill('sample');
	await button('Проверить сервер').click();
	await button('Отпечаток совпадает').click();
	await expect(page.getByText(/Caddy.*80.*443/)).toBeVisible();
	const use = button('Использовать 18443');
	await use.focus();
	await page.keyboard.press('Enter');
	await page.keyboard.press('Tab');
	await expect(page.getByLabel('Разрешённая сеть или IPv4')).toHaveValue('192.168.10.0/24');
	await expect(page.getByText(/Сетевой экран Ubuntu выключен/)).toBeVisible();
	await expect(button('Перенести и подключиться')).toBeEnabled();
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
		true
	);
	await button('Оставить только SSH').click();
	await expect(page.getByLabel('Разрешённая сеть или IPv4')).toHaveCount(0);
	await button('Отмена').click();
	await expect(button('Перенести на свой сервер')).toBeVisible();
});

test('после перезапуска открывает первичный отказ и добавляет правило UFW только с согласия владельца', async ({
	page
}) => {
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await page.getByRole('link', { name: 'Общие', exact: true }).click();
	await page.evaluate(() => {
		const ip = '192.168.10.15',
			source = '192.168.10.0/24',
			address = ip + ':18443';
		const support_id = 'a'.repeat(32),
			operation_id = 'b'.repeat(32),
			review_id = 'c'.repeat(32);
		const endpoint = { ip, bind: ip, source, https_port: 18443 };
		const https = {
			...endpoint,
			proxy: 'container',
			status: 'pending',
			revision: 'a'.repeat(64),
			publication_id: 'd'.repeat(32),
			ca_sha256: 'e'.repeat(64),
			local: 'ok',
			rule: 'available',
			rollback: 'none'
		};
		const issue = {
			stage: 'tcp',
			code: 'timeout',
			source: 'workstation',
			resource: address,
			checked_at: 1700000000
		};
		const pending = {
			stage: 'ready',
			ip,
			operation_id,
			route: 'ssh',
			support_id,
			remembered: true,
			problem: 'publish_failed',
			published: false,
			workstation: 'failed',
			issue,
			https
		};
		const inspection = {
			version: 1,
			docker: 'compatible',
			proxy: 'container',
			services: [],
			services_status: 'checked',
			checked_at: 1700000000,
			addresses_known: true,
			addresses: [{ address: ip, network: source }],
			http_port: 8080,
			https_port: 18443,
			running: 4,
			stopped: 2,
			ufw: 'active'
		};
		const previous = 'e'.repeat(32);
		const event = { section: 'vps', at: Date.now(), operation: support_id, failed: false };
		const entries = [
			{
				...event,
				id: '0',
				operation: previous,
				message: 'Проверка · server · nginx/config · /tmp/Заказ 123-456/token.conf',
				failed: true
			},
			{ ...event, id: '1', operation: previous, message: 'Откат публикации HTTPS завершён' },
			{
				...event,
				id: '2',
				operation: previous,
				message: 'Публикация не удалась',
				failed: true,
				httpsResult: true,
				httpsContext: {
					action: 'publish',
					cause: { source: 'server', stage: 'nginx', code: 'config' }
				}
			},
			{ ...event, id: '3', message: 'Connection refused', failed: true },
			{
				...event,
				id: '4',
				message: 'ufw status · код выхода 0\nstdout · Status: active\n18443/tcp ALLOW ' + source
			},
			{
				...event,
				id: '5',
				message: 'Проверка · workstation · tcp/timeout · ' + address,
				failed: true
			},
			{
				...event,
				id: '6',
				message: 'Маршрут SSH · HTTPS с рабочего места failed',
				failed: true,
				httpsResult: true,
				httpsContext: { action: 'diagnose', previous, cause: issue }
			},
			{
				...event,
				id: '7',
				operation: 'f'.repeat(32),
				message: 'Ошибка другой операции · предыдущая попытка ' + support_id,
				failed: true
			}
		];
		Object.defineProperty(window, '__TAURI_INTERNALS__', {
			configurable: true,
			value: {
				async invoke(
					name: string,
					args: {
						token?: string;
						action?: { kind: string; review_id: string; endpoint: typeof endpoint };
						supportId: string;
					}
				) {
					if (name === 'network_status')
						return { mode: 'client', vps_owner: true, vps_private: true, address };
					if (name === 'vps_status')
						return { ...pending, actions: ['diagnose'], ssh_checked: false, inspection: null };
					if (name === 'support_read')
						return { entries, os: 'Linux', version: '0.2.2', run: 'new' };
					if (name === 'vps_https' && args.token) {
						const result = {
							...pending,
							inspection,
							ssh_checked: true,
							review_id,
							support_id: args.supportId,
							previous_support_id: support_id
						};
						if (args.action?.kind === 'diagnose')
							return { ...result, actions: ['diagnose', 'allow', 'cancel'] };
						if (
							args.action?.kind === 'allow' &&
							args.action.review_id === review_id &&
							args.action.endpoint.source === source &&
							args.action.endpoint.bind === ip &&
							args.action.endpoint.https_port === 18443
						)
							return {
								...result,
								workstation: 'ok',
								issue: null,
								problem: null,
								actions: ['diagnose', 'renew'],
								published: true,
								address,
								invitation: 'MW1.synthetic',
								https: { ...https, status: 'confirmed', rule: 'owned' }
							};
					}
					throw new Error('Неожиданный вызов Tauri ' + name);
				}
			}
		});
	});
	await page.getByRole('link', { name: 'Сеть', exact: true }).click();
	await button('Мой сервер').click();
	await button('Подробности проверки').click();
	await button('Журнал этой попытки').click();
	await expect(button('Сохранить журнал (.txt)')).toBeEnabled();
	const text = await page.getByLabel('Содержимое файла').inputValue();
	expect(text.split('\n\n')[0]).toMatch(/Первичная причина.*tcp\/timeout/);
	expect(text).toContain('Connection refused');
	expect(text.split('\n\n')[0]).not.toContain('Ошибка другой операции');
	expect(text.split('\n\n')[0]).toContain('Откат публикации HTTPS завершён');
	expect(text.split('\n\n')[0]).toMatch(/Первичная причина.*nginx\/config.*123-456\/token.conf/);
	expect(text).toContain('Ошибка другой операции');
	expect(text).toContain('Все разделы · Вся история');
	expect(text).toContain('stdout · Status: active\n18443/tcp ALLOW 192.168.10.0/24');
	expect(text).toMatch(/личные данные.*Не пересылайте/);
	await expect(
		page
			.getByRole('dialog')
			.getByText(/Не пересылайте/)
			.filter({ visible: true })
			.first()
	).toBeVisible();
	const downloading = page.waitForEvent('download');
	await button('Сохранить журнал (.txt)').click();
	expect(await readFile(await (await downloading).path(), 'utf8')).toBe(text);
	await page.keyboard.press('Escape');
	await expect(button('Разрешить в UFW')).toHaveCount(0);
	await button('Проверить ещё раз').click();
	await button('Разрешить в UFW').click();
	await expect(page.getByRole('alertdialog')).toContainText(
		/192\.168\.10\.0\/24.*TCP.*192\.168\.10\.15.*18443/
	);
	await button('Отмена').click();
	await expect(button('Скопировать приглашение')).toHaveCount(0);
	await button('Разрешить в UFW').click();
	await button('Добавить правило и проверить').click();
	await expect(button('Скопировать приглашение')).toBeEnabled();
	await expect(button('Разрешить в UFW')).toHaveCount(0);
});
