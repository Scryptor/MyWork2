import type { Page } from '@playwright/test';

// У тестового сервера нет отдельного сетевого слушателя. Подставляем только
// ответ Tauri о его адресе. Вход, одноразовые коды, фото и WebSocket настоящие.
export async function emulateHost(page: Page) {
	await page.evaluate(() => {
		Object.defineProperty(window, '__TAURI_INTERNALS__', {
			configurable: true,
			value: {
				async invoke(name: string) {
					if (name !== 'network_status') throw new Error('Неожиданный вызов Tauri ' + name);
					return {
						mode: 'host',
						port: 8443,
						addresses: ['192.0.2.1:8443'],
						code: 'ABCD',
						discoverable: true
					};
				}
			}
		});
	});
}
