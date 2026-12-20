import { describe, expect, it, vi } from 'vitest';
import { isSignIn, loginPath, safeNext, saveLogin, savedLogins } from './login.js';

const ORIGIN = 'http://127.0.0.1:4174';

describe('safeNext', () => {
	it('keeps a path of this program with its query', () => {
		expect(safeNext('/orders?chips=all', ORIGIN)).toBe('/orders?chips=all');
		expect(safeNext('/orders/15#history', ORIGIN)).toBe('/orders/15#history');
	});

	it('anything else goes to /orders', () => {
		for (const raw of [
			null,
			'',
			'orders',
			'//evil.example/x',
			'/.//example.com',
			'/orders/..//example.com',
			'/\\evil.example',
			'https://evil.example/',
			'javascript:alert(1)',
			'/login?next=/orders'
		]) {
			expect(safeNext(raw, ORIGIN)).toBe('/orders');
		}
	});
});

describe('loginPath', () => {
	it('carries the current page in next', () => {
		expect(loginPath('/orders?chips=all')).toBe('/login?next=%2Forders%3Fchips%3Dall');
	});
	it('the login page and the root need no next', () => {
		expect(loginPath('/login?next=%2Forders')).toBe('/login');
		expect(loginPath('/')).toBe('/login');
	});
});

describe('isSignIn', () => {
	it('is the sign-in page, with or without «next»', () => {
		const at = (path: string) => new URL(path, 'http://127.0.0.1:4174');
		expect(isSignIn(at('/login'))).toBe(true);
		expect(isSignIn(at('/login?next=%2Forders%2F5'))).toBe(true);
		expect(isSignIn(at(loginPath('/orders/5')))).toBe(true);
		expect(isSignIn(at('/orders'))).toBe(false);
		expect(isSignIn(at('/orders/5'))).toBe(false);
		expect(isSignIn(at('/loginx'))).toBe(false);
	});
});

describe('список логинов на рабочем месте', () => {
	it('хранит только логины без повторов, последнего сотрудника показывает первым', () => {
		localStorage.removeItem('mw.logins');
		saveLogin('Мастер');
		saveLogin('Приёмщик');
		saveLogin('Мастер');
		expect(savedLogins()).toEqual(['Мастер', 'Приёмщик']);
		localStorage.removeItem('mw.logins');
	});

	it('не мешает входу при повреждённом или недоступном хранилище', () => {
		localStorage.setItem('mw.logins', '{');
		expect(savedLogins()).toEqual([]);
		localStorage.removeItem('mw.logins');
		vi.stubGlobal('localStorage', null);
		try {
			expect(() => saveLogin('Мастер')).not.toThrow();
			expect(savedLogins()).toEqual([]);
		} finally {
			vi.unstubAllGlobals();
		}
	});
});
