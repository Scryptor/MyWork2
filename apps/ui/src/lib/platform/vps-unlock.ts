import { desktopCommand } from './app.js';

// Адрес, пользователь и ключ сервера уже привязаны к этому рабочему месту в Rust.
export type UnlockMethod = 'saved' | 'password' | 'file';

export function unlockVps(method: UnlockMethod, secret: string, start: boolean, sudo: string) {
	return desktopCommand('vps_unlock', {
		password: method === 'password' ? secret : null,
		passphrase: method === 'password' ? null : secret || null,
		file: method === 'file',
		start,
		sudoPassword: method === 'saved' ? null : sudo || null
	});
}
