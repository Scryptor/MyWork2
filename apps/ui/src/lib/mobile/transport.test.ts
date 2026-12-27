// @vitest-environment node
import { expect, it } from 'vitest';
import { plainNetwork, privateIPv4 } from './transport.js';

it('для HTTP на хосте подходят только обычные записи частных IPv4', () => {
	for (const ip of ['10.0.0.1', '172.16.0.1', '172.31.255.254', '192.168.10.3'])
		expect(privateIPv4(ip)).toBe(true);
	for (const ip of [
		'172.15.255.255',
		'172.32.0.1',
		'192.169.1.1',
		'127.0.0.1',
		'169.254.1.1',
		'::1',
		'10.0.0.1:80',
		'10.0.1',
		'10.0.01.4',
		'10.0.256.1',
		'10.0.0.1.example',
		'10.0.0.1/other'
	])
		expect(privateIPv4(ip)).toBe(false);
});

it('предупреждение о передаче данных по HTTP нужно на сетевом адресе, включая имя сервера', () => {
	for (const origin of ['http://192.168.10.1', 'http://shop.test:88', 'http://[fd00::1]'])
		expect(plainNetwork(new URL(origin))).toBe(true);
	for (const origin of [
		'https://shop.test',
		'http://127.0.0.1:8400',
		'http://localhost',
		'http://[::1]'
	])
		expect(plainNetwork(new URL(origin))).toBe(false);
});
