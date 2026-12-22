import type { requestFile } from '#lib/api/client.js';
import { sessionGuard } from '#lib/orders/write-context.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { desktopCommand } from './app.js';
import { downloadBlob, downloadBlobUrl } from './download.js';
import { isTauri } from './tauri.js';

/** Путь возвращает окно после сохранения. Для открытия нужен только адрес этой выгрузки. */
function notifySaved(path: string, url: string, active: () => boolean) {
	if (!active()) return;
	toast.show({
		message: 'Файл сохранён',
		tone: 'success',
		duration: 0,
		action: {
			label: path,
			multiline: true,
			async run() {
				if (!active()) return;
				try {
					await desktopCommand('open_excel_export', { url });
				} catch (error) {
					if (!active()) return;
					const message = error instanceof Error ? error.message : 'Не удалось открыть таблицу.';
					toast.show({ tone: 'danger', message: message + ' ' + path, duration: 0 });
				}
			}
		}
	});
}

export async function downloadExcel(
	fallback: string,
	load: () => ReturnType<typeof requestFile>
): Promise<void> {
	const active = sessionGuard();
	const { filename, blob } = await load();
	if (!active()) return;
	const name = filename ?? fallback;
	if (!isTauri()) return downloadBlob(name, blob);
	const url = URL.createObjectURL(blob);
	try {
		const { Channel } = await import('@tauri-apps/api/core');
		const saved = new Channel<string>((path) => notifySaved(path, url, active));
		await desktopCommand('watch_excel_export', { url, saved });
	} catch {
		// В старой настольной программе останется обычное системное уведомление.
	}
	if (!active()) {
		URL.revokeObjectURL(url);
		return;
	}
	downloadBlobUrl(name, url);
}
