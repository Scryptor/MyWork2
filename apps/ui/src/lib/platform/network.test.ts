import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, expect, it } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { leaveDesktop } from './fake-desktop.js';
import { exportPhoneCa, setLanHttp, setPhoneHttps, setHost, pickPhonePem } from './network.js';

afterEach(leaveDesktop);
afterEach(clearToken);

it('передаёт параметры телефона при запуске хоста, из системного диалога берёт лишь путь', async () => {
	const commands: [string, unknown][] = [];
	mockIPC((command, args) => {
		if (command === 'plugin:dialog|open') return '/folder/certificate.pem';
		commands.push([command, args]);
		return null;
	});
	const http = { ip: '192.168.10.2', port: 80, photos_only: true };
	const chain = await pickPhonePem('chain');
	expect(chain).toBe('/folder/certificate.pem');
	const phone = {
		ip: http.ip,
		port: 9443,
		custom: { hostname: 'shop.example', chain: chain!, key: '/folder/key.pem' }
	};
	setToken('test-session', false, 1);
	await setHost(8443, { phone });
	await setHost(8443, { http });
	await setHost(8443);
	expect(commands).toEqual([
		['set_host', { token: 'test-session', port: 8443, phone }],
		['set_host', { token: 'test-session', port: 8443, http }],
		['set_host', { token: 'test-session', port: 8443 }]
	]);
});

it('передаёт в программу адрес HTTPS и сохраняет сертификат только после выбора папки', async () => {
	const commands: [string, unknown][] = [];
	let chosen: string | null = null;
	mockIPC((command, args) => {
		if (command === 'plugin:dialog|open') return chosen;
		commands.push([command, args]);
		return command === 'export_phone_ca' ? 'MyWork.cer' : null;
	});
	const config = { ip: '192.168.10.2', port: 9443 };
	setToken('test-session', false, 1);
	await setPhoneHttps(config);
	expect(await exportPhoneCa()).toBeNull();
	chosen = '/folder';
	expect(await exportPhoneCa()).toBe('MyWork.cer');
	await setPhoneHttps(null);
	expect(commands).toEqual([
		['set_phone_https', { token: 'test-session', config }],
		['export_phone_ca', { token: 'test-session', parent: chosen }],
		['set_phone_https', { token: 'test-session', config: null }]
	]);
});

it('передаёт в программу настройки HTTP и действующий на момент команды сеанс', async () => {
	const commands: [string, unknown][] = [];
	mockIPC((command, args) => {
		commands.push([command, args]);
		return null;
	});
	const config = { ip: '192.168.10.2', port: 80, photos_only: true };
	setToken('test-session', false, 1);
	await setLanHttp(config);
	setToken('test-next', false, 1);
	await setLanHttp(null);
	expect(commands).toEqual([
		['set_lan_http', { token: 'test-session', config }],
		['set_lan_http', { token: 'test-next', config: null }]
	]);
});
