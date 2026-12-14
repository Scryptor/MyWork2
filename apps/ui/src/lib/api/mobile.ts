import type { LoginResponse } from '$api/LoginResponse';
import type { MobileCamera } from '$api/MobileCamera';
import type { MobileCode } from '$api/MobileCode';
import type { MobileLogin } from '$api/MobileLogin';
import type { MobileTarget } from '$api/MobileTarget';
import type { MobileTicket } from '$api/MobileTicket';
import type { MobileTicketStatus } from '$api/MobileTicketStatus';
import { currentSessionToken, request } from './client.js';

export async function createTicket(target: MobileTarget) {
	// Проверять и отзывать билет может только выдавший его сеанс. Другая вкладка
	// может сменить токен во время запроса. Сохраняем исходный только в замыкании.
	const token = currentSessionToken();
	const ticket = await request<MobileTicket>('POST', '/mobile/tickets', { body: target, token });
	const options = {
		body: { code: ticket.code } satisfies MobileCode,
		token,
		quietUnauthenticated: true
	};
	const status = (signal: AbortSignal) =>
		request<MobileTicketStatus>('POST', '/mobile/status', { ...options, signal });
	const revoke = () => request<void>('POST', '/mobile/revoke', { ...options, keepalive: true });
	return { ...ticket, status, revoke };
}

export const openCamera = (code: string) =>
	request<MobileCamera>('POST', '/mobile/camera', {
		body: { code } satisfies MobileCode,
		token: null,
		quietUnauthenticated: true
	});

export const redeemLogin = (code: string, pin: string) =>
	request<LoginResponse>('POST', '/mobile/login', {
		body: { code, pin } satisfies MobileLogin,
		token: null,
		quietUnauthenticated: true
	});
