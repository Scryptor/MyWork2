import type { ChangePasswordRequest } from '$api/ChangePasswordRequest';
import type { CurrentUser } from '$api/CurrentUser';
import type { LoginRequest } from '$api/LoginRequest';
import type { LoginResponse } from '$api/LoginResponse';
import type { ServerInfo } from '$api/ServerInfo';
import { currentSessionToken, request, requestWithHeaders } from './client.js';
import { clearToken } from './session.js';

export const serverInfoWithHeaders = () => requestWithHeaders<ServerInfo>('GET', '/server-info');
export const serverInfo = async () => (await serverInfoWithHeaders()).data;

export const me = () => request<CurrentUser>('GET', '/auth/me');

export const login = (req: LoginRequest) =>
	request<LoginResponse>('POST', '/auth/login', { body: req });

export async function logout(): Promise<void> {
	// Соседняя вкладка может получить 401 от фонового запроса раньше ответа на выход.
	// К этому моменту она уже должна видеть в хранилище, что сотрудник вышел.
	const token = currentSessionToken();
	clearToken();
	if (token) await revokeToken(token);
}

export const changePassword = (req: ChangePasswordRequest) =>
	request<void>('POST', '/auth/password', { body: req });

/** Closes a session on the server by its token, for a tab that lost it; a failure changes nothing. */
export async function revokeToken(token: string): Promise<void> {
	try {
		await request<void>('POST', '/auth/logout', {
			token,
			keepalive: true,
			quietUnauthenticated: true
		});
	} catch {
		// the token is dead already, or there is no connection: it expires by itself
	}
}
