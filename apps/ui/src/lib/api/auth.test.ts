// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import { logout } from './auth.js';
import { clearToken, getToken, setToken } from './session.js';

afterEach(() => {
	vi.unstubAllGlobals();
	clearToken();
});

it('выход убирает токен и не ждёт ответа на его отзыв', async () => {
	setToken('current', true, 7);
	let release!: (response: Response) => void;
	const request = new Promise<Response>((resolve) => (release = resolve));
	const fetch = vi.fn(() => request);
	vi.stubGlobal('fetch', fetch);

	const done = vi.fn();
	const exiting = logout().then(done);
	try {
		await Promise.resolve();
		expect(fetch).toHaveBeenCalledWith(expect.stringMatching(/\/auth\/logout$/), expect.anything());
		expect(getToken()).toBeNull();
		expect(done).toHaveBeenCalledOnce();
	} finally {
		release(new Response(null, { status: 204 }));
		await exiting;
	}
});
