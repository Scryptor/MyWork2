import type { VpsStatus } from '#lib/platform/vps.js';

// У команд Tauri разные типы параметров и результатов. Пишем факты операции
// отдельно от содержимого печатных страниц, реквизитов входа и билетов доступа.
const fields = new Set([
	'id',
	'operationId',
	'operation_id',
	'profileId',
	'login',
	'timezone',
	'method',
	'known',
	'changed',
	'key_only',
	'remember',
	'remembered',
	'managedKey',
	'rememberSudo',
	'return_issue',
	'file',
	'start',
	'manual',
	'forget',
	'open',
	'address',
	'port',
	'host',
	'ip',
	'bind',
	'hostname',
	'source',
	'http_port',
	'https_port',
	'fingerprint',
	'discoverable',
	'photos_only',
	'secure',
	'vps',
	'vps_private',
	'vps_owner',
	'vps_archived',
	'kind',
	'publish',
	'published',
	'transfer',
	'stage',
	'install_docker',
	'ssh_checked',
	'ssh_restart_required',
	'free_bytes',
	'transfer_bytes',
	'sent_bytes',
	'total_bytes',
	'backup_at',
	'certificate_expires',
	'system',
	'path',
	'subfolder',
	'parent',
	'filename',
	'printer',
	'copies',
	'dpi',
	'widthMm',
	'heightMm',
	'label',
	'preview',
	'version',
	'update_version',
	'mode',
	'current',
	'platform',
	'received',
	'total',
	'size'
]);
const nested = new Set([
	'target',
	'config',
	'custom',
	'request',
	'phone',
	'http',
	'owner',
	'action',
	'endpoint',
	'approval',
	'credential'
]);

export function commandFields(value: unknown, parent = ''): string {
	if (!value || typeof value !== 'object' || Array.isArray(value) || ArrayBuffer.isView(value))
		return '';
	const parts: string[] = [];
	for (const [key, item] of Object.entries(value)) {
		if (
			(fields.has(key) || (key === 'phone' && typeof item === 'number')) &&
			(typeof item === 'string' || typeof item === 'number' || typeof item === 'boolean')
		)
			parts.push(key + '=' + item);
		else if (item === null && ['port', 'host', 'phone', 'config', 'http', 'https'].includes(key))
			parts.push(key + '=null');
		else if (nested.has(key) || (parent === 'approval' && key === 'https'))
			parts.push(commandFields(item, key));
		else if (key === 'pagesBase64' && Array.isArray(item)) parts.push('Страниц ' + item.length);
		else if (['addresses', 'actions', 'mediaMm'].includes(key))
			parts.push(key + '=' + JSON.stringify(item));
	}
	return parts.filter(Boolean).join(' · ');
}

export function commandResult(command: string, value: unknown) {
	if (value === undefined) return '';
	if (value === null || typeof value !== 'object') return 'Результат · ' + String(value);
	if (command === 'list_printers' && Array.isArray(value)) return 'Принтеров · ' + value.length;
	if (command === 'prepare_transfer' && Array.isArray(value)) {
		const [folder, report] = value;
		return [folder, ...Object.entries(report ?? {}).map(([key, n]) => key + '=' + n)].join(' · ');
	}
	if (Array.isArray(value)) return 'Результат · ' + JSON.stringify(value);
	const result = value as Record<string, unknown>;
	const parts = [commandFields(value)];
	if (command === 'check_network_ports') parts.unshift('Доступно');
	if (command === 'vps_check' || command === 'vps_install') {
		if (result.inspection) parts.push('Осмотр · ' + JSON.stringify(result.inspection));
		if (result.issue) parts.push('Причина · ' + JSON.stringify(result.issue));
	}
	return parts.filter(Boolean).join(' · ');
}

export function httpsDetails(status: Partial<VpsStatus>, diagnose = false) {
	// После потери ответа в профиле могут оставаться сведения прошлого осмотра.
	const https = status.https?.revision === null ? undefined : status.https;
	const issue = status.issue;
	const saved =
		diagnose &&
		status.workstation !== 'failed' &&
		https?.local !== 'failed' &&
		issue &&
		[https?.issue, https?.rollback_issue].some(
			(old) =>
				old &&
				old.source === issue.source &&
				old.stage === issue.stage &&
				old.code === issue.code &&
				old.resource === issue.resource &&
				old.checked_at === issue.checked_at &&
				old.expected === issue.expected &&
				old.actual === issue.actual
		);
	const failed =
		!saved &&
		(!!issue ||
			status.workstation === 'failed' ||
			https?.local === 'failed' ||
			https?.rollback === 'failed');
	const fields = [
		['route', status.route],
		['workstation', status.workstation],
		['https', https?.status],
		['local', https?.local],
		['rollback', https?.rollback],
		['problem', failed ? status.problem : null],
		[saved ? 'Сохранённая причина' : 'проверка', issue ? JSON.stringify(issue) : null],
		['публикация', https ? JSON.stringify(https) : null]
	];
	const details = fields
		.filter(([, value]) => typeof value === 'string')
		.map(([key, value]) => key + '=' + value)
		.join(' · ');
	return { failed, details };
}
