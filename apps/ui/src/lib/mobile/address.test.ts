// @vitest-environment node
import { expect, it } from 'vitest';
import { addresses, mobileLink, qrRows } from './address.js';

const key = 'b1'.repeat(32);

it('берёт адрес сетевого слушателя, а не адрес окна', () => {
	expect(addresses({ mode: 'local', problem: null })).toEqual([]);
	expect(
		addresses({
			mode: 'host',
			port: 8443,
			addresses: ['127.0.0.1:8443', '192.168.10.3:8443', '10.1.1.5:8443', '192.168.10.3:8443'],
			code: 'ABCD',
			discoverable: true
		})
	).toEqual(['https://192.168.10.3:8443', 'https://10.1.1.5:8443']);
	expect(addresses({ mode: 'client', address: 'shop.example:443', code: 'ABCD' })).toEqual([
		'https://shop.example'
	]);
	expect(addresses('https://shop.example:8000')).toEqual(['https://shop.example:8000']);
	for (const bad of [
		'http://workshop.example',
		'http://127.0.0.1',
		'http://169.254.0.1',
		'http://192.0.2.1:8080',
		'http://192.168.10.2:0',
		'http://user@192.168.10.2',
		'http://192.168.10.2/orders',
		'http://192.168.10.2?secret=123',
		'http://192.168.10.2/#code',
		'https://localhost:5000',
		'https://127.1:5000',
		'https://[::1]:5000',
		'https://user@shop.example',
		'https://shop.example/orders',
		'https://shop.example?secret=123',
		'https://shop.example/#code',
		'https://0.0.0.0'
	])
		expect(addresses(bad)).toEqual([]);
});

it('в браузере оставляет HTTP только для адреса локальной сети', () => {
	expect(addresses('http://10.0.0.3:80')).toEqual(['http://10.0.0.3']);
	expect(addresses('http://172.31.0.8:8080')).toEqual(['http://172.31.0.8:8080']);
});

it('выбирает HTTPS телефона для входа и съёмки, пока адрес доступен', () => {
	const host = {
		mode: 'host' as const,
		port: 8443,
		addresses: ['10.0.0.4:8443', '192.168.10.2:8443'],
		code: 'ABCD',
		discoverable: true,
		phone: {
			ip: '192.168.10.2',
			hostname: '192.168.10.2',
			port: 9443,
			fingerprint: 'AB'.repeat(32)
		}
	};
	const https = ['https://10.0.0.4:8443', 'https://192.168.10.2:8443'];
	for (const kind of ['login', 'draft', 'order'] as const) {
		expect(addresses(host, kind)).toEqual(['https://192.168.10.2:9443', ...https]);
	}
	host.phone.port = 443;
	expect(addresses(host, 'login')[0]).toBe('https://192.168.10.2');
	const custom = { ...host, phone: { ...host.phone, hostname: 'shop.example', fingerprint: null } };
	expect(addresses(custom, 'order')).toEqual(['https://shop.example', ...https]);
	host.addresses.pop();
	expect(addresses(host, 'login')).toEqual([https[0]]);
	expect(addresses(custom, 'order')).toEqual([https[0]]);
});

it('для QR снимков выбирает включённый HTTP, для входа требует отдельного разрешения', () => {
	const host = {
		mode: 'host' as const,
		port: 8443,
		addresses: ['10.0.0.4:8443', '192.168.10.2:8443'],
		code: 'ABCD',
		discoverable: true,
		http: { ip: '192.168.10.2', port: 80, photos_only: true }
	};
	const https = ['https://10.0.0.4:8443', 'https://192.168.10.2:8443'];
	expect(addresses(host, 'draft')).toEqual(['http://192.168.10.2', ...https]);
	expect(addresses(host, 'order')).toEqual(['http://192.168.10.2', ...https]);
	expect(addresses(host, 'login')).toEqual(https);
	host.http = { ...host.http, photos_only: false, port: 88 };
	expect(addresses(host, 'login')).toEqual(['http://192.168.10.2:88', ...https]);
	host.addresses.pop();
	expect(addresses(host, 'order')).toEqual([https[0]]);
});
it('код находится только во фрагменте ссылки, отдельно от PIN и адреса заказа', () => {
	expect(mobileLink('https://shop.example', { kind: 'login' }, key)).toBe(
		'https://shop.example/pair#' + key
	);
	expect(mobileLink('https://shop.example', { kind: 'order', order_id: 703 }, key)).toBe(
		'https://shop.example/capture#' + key
	);
	expect(mobileLink('https://shop.example', { kind: 'draft', draft_key: 'secret' }, key)).toBe(
		'https://shop.example/capture#' + key
	);
});
it('строит квадрат с четырьмя свободными модулями у каждого края', () => {
	const rows = qrRows('https://shop.example/pair#' + key);
	expect(rows.length).toBeGreaterThan(30);
	expect(rows.every((row) => row.length === rows.length && /^0000[01]+0000$/.test(row))).toBe(true);
	for (const row of [...rows.slice(0, 4), ...rows.slice(-4)]) expect(row).not.toContain('1');
	expect(rows[4]?.slice(4, 11)).toBe('1111111');
});

it('не создаёт адрес QR из закрытого VPS даже при публичном IP', () => {
	expect(
		addresses({ mode: 'client', address: '203.0.113.44', code: '', vps_private: true })
	).toEqual([]);
});
