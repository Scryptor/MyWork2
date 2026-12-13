import { getToken } from '#lib/api/session.js';
import { desktopCommand } from './app.js';
import { isTauri } from './tauri.js';

const hour = 3600000;
export function maintainVps(notify: () => void) {
	const token = getToken();
	if (!isTauri() || !token) return;
	let stopped = false;
	let busy = false;
	let warned = false;
	let next = 0;
	async function check() {
		if (stopped || busy || getToken() !== token || Date.now() < next) return;
		busy = true;
		next = Date.now() + hour;
		try {
			const due = await desktopCommand<boolean>('vps_maintain', { token });
			if (due && !warned && !stopped && getToken() === token) {
				warned = true;
				notify();
			}
		} catch {
			// При недоступной сети снова проверим при следующем подключении.
			next = Date.now() + 60000;
		} finally {
			busy = false;
		}
	}
	const wake = () => {
		if (!document.hidden) void check();
	};
	void check();
	const timer = window.setInterval(check, 24 * hour);
	document.addEventListener('visibilitychange', wake);
	window.addEventListener('online', wake);
	return () => {
		stopped = true;
		window.clearInterval(timer);
		document.removeEventListener('visibilitychange', wake);
		window.removeEventListener('online', wake);
	};
}
