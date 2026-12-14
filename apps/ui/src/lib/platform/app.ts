// Команды настольной программы для перезапуска, открытия файлов и папок.

import type { InvokeArgs } from '@tauri-apps/api/core';
import { orderFileTicket } from '#lib/api/attachments.js';
import { currentSessionToken } from '#lib/api/client.js';
import { getToken } from '#lib/api/session.js';
import { sessionEpoch } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { isTauri } from '#lib/platform/tauri.js';
import { beginSupport, type SupportEvent } from '#lib/support/journal.js';

/** Only the program can restart itself and open a folder of this computer. */
export function canControlProgram(): boolean {
	return isTauri();
}

const networkFailures = new Map<string, SupportEvent>([
	['network_status', 'statusFailed'],
	['check_network_ports', 'portsFailed'],
	['set_host', 'hostFailed'],
	['set_lan_http', 'phoneError'],
	['set_phone_https', 'phoneError'],
	['export_phone_ca', 'certificateFailed'],
	['find_workshops', 'searchFailed'],
	['inspect_workshop', 'addressFailed'],
	['start_desktop_pairing', 'pairFailed'],
	['cancel_desktop_pairing', 'pairFailed'],
	['desktop_pairing_active', 'pairFailed'],
	['use_workshop', 'connectFailed'],
	['leave_workshop', 'leaveFailed'],
	['vps_probe', 'vpsCheckFailed'],
	['vps_check', 'vpsCheckFailed'],
	['vps_install', 'vpsInstallFailed'],
	['vps_connect', 'vpsConnectFailed']
]);

/** A command of the program; its error (a Russian string) becomes an `Error` with that text. */
export async function desktopCommand<T = void>(command: string, args?: InvokeArgs): Promise<T> {
	if (!isTauri()) throw new Error(ru.platform.onlyInProgram);
	const finish = beginSupport();
	const token = getToken();
	const { invoke } = await import('@tauri-apps/api/core');
	try {
		return await invoke<T>(command, args);
	} catch (e) {
		const event = networkFailures.get(command) ?? (command.startsWith('vps_') ? 'vpsFailed' : null);
		if (event && token === getToken()) finish(event);
		const message = typeof e === 'string' ? e : e instanceof Error ? e.message : ru.platform.failed;
		throw new Error(message, { cause: e });
	}
}

/** Restarts the program: the server stops and the data folder is released before the new copy starts. */
export const restartProgram = () => desktopCommand('restart_app');

/** Программе достаточно номера заказа и билета на одну временную копию. */
export async function openOrderFile(id: number, name: string): Promise<void> {
	const epoch = sessionEpoch();
	const ticket = await orderFileTicket(id, name);
	if (!ticket) return;
	await desktopCommand('prepare_order_file', { id, ticket });
	// Если за время передачи сотрудник вышел, удаляем копию без запуска просмотрщика.
	await desktopCommand('finish_order_file', { ticket, open: epoch === sessionEpoch() });
}

/** Показывает текущую папку копий на компьютере мастерской. */
export const openFolder = (path: string) =>
	desktopCommand('open_folder', { path, token: getToken() ?? '' });

/** Путь к файлам определяет программа по номеру. На другом рабочем месте показываем список в MyWork. */
export async function openWorkFolder(id: number, subfolder: string): Promise<boolean> {
	if (!isTauri()) return false;
	return desktopCommand<boolean>('open_work_folder', {
		id,
		subfolder,
		token: currentSessionToken() ?? ''
	});
}
