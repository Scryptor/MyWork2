// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import { createTicket, openCamera, redeemLogin } from './mobile.js';
import { setToken, clearToken, getToken } from './session.js';

afterEach(() => {
	vi.unstubAllGlobals();
	clearToken();
});

it('получает и отзывает код от сотрудника, погашает без доступа к сессии другого пользователя', async () => {
	const sent: {
		url: string;
		token: string | null;
		body: unknown;
		keepalive: boolean | undefined;
	}[] = [];
	vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
		sent.push({
			url,
			token: new Headers(init.headers).get('Authorization'),
			body: JSON.parse(String(init.body)),
			keepalive: init.keepalive
		});
		return new Response(JSON.stringify({ code: 'photo-key' }));
	});
	setToken('workstation', false, 2);
	const issued = createTicket({ kind: 'draft', draft_key: 'draft' });
	setToken('otherTab', false, 2);
	const ticket = await issued;
	await ticket.status(new AbortController().signal);
	await openCamera('photo-key');
	await redeemLogin('login-key', '001020');
	await ticket.revoke();
	expect(sent).toEqual([
		{
			url: '/api/v1/mobile/tickets',
			token: 'Bearer workstation',
			body: { kind: 'draft', draft_key: 'draft' }
		},
		{ url: '/api/v1/mobile/status', token: 'Bearer workstation', body: { code: 'photo-key' } },
		{ url: '/api/v1/mobile/camera', token: null, body: { code: 'photo-key' } },
		{ url: '/api/v1/mobile/login', token: null, body: { code: 'login-key', pin: '001020' } },
		{
			url: '/api/v1/mobile/revoke',
			token: 'Bearer workstation',
			body: { code: 'photo-key' },
			keepalive: true
		}
	]);
	expect(getToken()).toBe('otherTab');
});
