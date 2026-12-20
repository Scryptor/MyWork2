import { afterEach, expect, it } from 'vitest';
import { clearToken, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { sessionGuard, writeContext } from './write-context.js';

afterEach(() => clearToken());

it('проверяет автора и смену сеанса, для повтора платежа сохраняет строгое ограничение токена', () => {
	setToken('сессия-1', true, 1);
	const active = sessionGuard();
	const payment = writeContext(() => true);
	localStorage.setItem('mw.session', JSON.stringify({ token: 'сессия-2', user_id: 1 }));
	expect(active()).toBe(true);
	expect(payment.mayRetry()).toBe(false);
	localStorage.setItem('mw.session', JSON.stringify({ token: 'сессия-3', user_id: 2 }));
	expect(active()).toBe(false);
});

it('не принимает даже прежний токен после завершения сеанса', () => {
	setToken('сессия-1', true, 1);
	const active = sessionGuard();
	resetSession();
	expect(active()).toBe(false);
});
