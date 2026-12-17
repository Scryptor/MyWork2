// Команды настольной программы для перезапуска, открытия файлов и папок.

import type { InvokeArgs } from '@tauri-apps/api/core';
import { orderFileTicket } from '#lib/api/attachments.js';
import { currentSessionToken } from '#lib/api/client.js';
import { getToken } from '#lib/api/session.js';
import { sessionEpoch } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { isTauri } from '#lib/platform/tauri.js';
import type { VpsStatus } from './vps.js';
import { causeText } from '#lib/support/sanitize.js';
import {
	withOperation,
	currentSupport,
	eventLabel,
	supportId,
	trace,
	type SupportEvent
} from '#lib/support/journal.js';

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

// Серверные операции могут повторяться в рамках одного переноса.
const independentAttempts = new Set([
	'check_network_ports',
	'vps_unlock',
	'vps_probe',
	'vps_check',
	'vps_https',
	'vps_forget',
	'vps_recheck',
	'vps_backup',
	'vps_verify_backup',
	'vps_restart',
	'vps_upgrade',
	'inspect_workshop',
	'use_workshop'
]);
function diagnosticArgs(value: unknown, depth = 0): string {
	if (
		depth > 2 ||
		!value ||
		typeof value !== 'object' ||
		Array.isArray(value) ||
		ArrayBuffer.isView(value)
	)
		return '';
	const fields = [];
	for (const [key, item] of Object.entries(value)) {
		if ((key === 'host' || key === 'phone') && typeof item === 'number')
			fields.push(key + '=' + item);
		if (
			[
				'address',
				'path',
				'subfolder',
				'port',
				'login',
				'ip',
				'version',
				'mode',
				'parent',
				'printer',
				'copies',
				'hostname',
				'publish',
				'transfer',
				'filename',
				'stage',
				'published',
				'fingerprint',
				'http_port',
				'https_port'
			].includes(key) &&
			['string', 'number', 'boolean'].includes(typeof item)
		)
			fields.push(key + '=' + item);
		if (['target', 'config', 'request', 'phone', 'http', 'owner'].includes(key))
			fields.push(diagnosticArgs(item, depth + 1));
	}
	return fields.filter(Boolean).join(' · ');
}

function httpsDetails(status: Partial<VpsStatus>) {
	// После потери ответа в профиле могут оставаться сведения прошлого осмотра.
	const https = status.https?.revision === null ? undefined : status.https;
	const failed =
		!!status.issue ||
		status.workstation === 'failed' ||
		https?.local === 'failed' ||
		https?.rollback === 'failed';
	const fields = [
		['route', status.route],
		['workstation', status.workstation],
		['https', https?.status],
		['local', https?.local],
		['rollback', https?.rollback],
		['problem', failed ? status.problem : null]
	];
	const details = fields
		.filter(([, value]) => typeof value === 'string' && /^[a-z_]{1,32}$/.test(value))
		.map(([key, value]) => key + '=' + value)
		.join(' · ');
	return { failed, details };
}

export async function desktopCommand<T = void>(command: string, args?: InvokeArgs): Promise<T> {
	if (!isTauri()) throw new Error(ru.platform.onlyInProgram);
	const current = currentSupport();
	const start = performance.now();
	const attempt = independentAttempts.has(command) ? supportId() : undefined;
	const token = getToken();
	const event = networkFailures.get(command) ?? (command.startsWith('vps_') ? 'vpsFailed' : null);
	const def = event && eventLabel(event);
	const section = def?.section ?? 'app';
	function record(failed: boolean, value: unknown) {
		if (!current() || getToken() !== token) return;
		try {
			const outcome = (!failed && value && typeof value === 'object' ? value : {}) as Record<
				string,
				unknown
			>;
			const input = args as Record<string, unknown> | undefined;
			const probe = command === 'vps_probe' && !failed;
			// У опроса свой ключ, чтобы он не попал в историю старой попытки
			// даже у прежнего профиля с совпадающими номерами.
			const key =
				command === 'vps_status' && typeof outcome.operation_id === 'string'
					? 'status-' + outcome.operation_id
					: probe
						? (outcome.operation_id ?? attempt)
						: (attempt ?? outcome.support_id ?? input?.operationId ?? outcome.operation_id);
			const operation =
				typeof key === 'string' && /^[a-zA-Z0-9_-]{1,128}$/.test(key) ? key : supportId();
			// Открытие SSH может вернуть проблему предыдущей попытки HTTPS.
			const https = command === 'vps_https';
			const check = https && outcome.support_id === attempt ? httpsDetails(outcome) : undefined;
			const message = [
				failed && def ? def.message : command,
				failed ? command : https ? 'ответ получен' : 'выполнено',
				probe ? 'Проверка SSH · ' + attempt : '',
				command === 'check_network_ports'
					? 'Запрошено · ' + diagnosticArgs(args)
					: https
						? ''
						: diagnosticArgs(args),
				command === 'check_network_ports' && !failed
					? 'Доступно · ' + diagnosticArgs(outcome)
					: diagnosticArgs(outcome),
				check?.details,
				failed ? causeText(value) : '',
				'длительность ' + Math.round(performance.now() - start) + ' мс'
			]
				.filter(Boolean)
				.join(' · ');
			trace(
				section,
				message,
				failed || !!check?.failed,
				operation,
				undefined,
				/_(status|progress|active)$/.test(command)
			);
			if (
				command === 'update_status' &&
				typeof outcome.interrupted === 'string' &&
				outcome.interrupted
			)
				trace('app', 'Обновление прервано · ' + outcome.interrupted, true, operation);
			const problem = outcome.problem || outcome.phone_problem;
			if (
				typeof problem === 'string' &&
				command !== 'vps_status' &&
				command !== 'vps_forget' &&
				(!https || !outcome.support_id)
			)
				trace(section, command + ' · ' + problem, true, operation);
			return operation;
		} catch {
			/* Диагностика не должна прерывать работу. */
		}
	}
	const { invoke } = await import('@tauri-apps/api/core');
	try {
		if (
			command.startsWith('vps_') &&
			args &&
			'token' in args &&
			(!current() || getToken() !== token)
		)
			throw new Error('denied');
		const result = await invoke<T>(command, attempt ? { ...args, supportId: attempt } : args);
		const operation = record(false, result);
		if (
			(command === 'check_network_ports' || command === 'inspect_workshop') &&
			result &&
			typeof result === 'object'
		)
			withOperation(result, operation);
		return result;
	} catch (e) {
		const id = record(true, e);
		const message = typeof e === 'string' ? e : e instanceof Error ? e.message : ru.platform.failed;
		throw withOperation(new Error(message, { cause: e }), id);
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
