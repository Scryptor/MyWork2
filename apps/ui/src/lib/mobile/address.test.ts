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
		'http://10.0.0.3',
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
