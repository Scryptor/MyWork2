import { getToken } from '#lib/api/session.js';
import { desktopCommand } from './app.js';

export interface SshTarget {
	ip: string;
	port: number;
	login: string;
}

export type Credential =
	| { method: 'password'; password: string }
	| { method: 'key_file'; passphrase: string | null }
	| { method: 'agent'; fingerprint: string }
	| { method: 'saved'; passphrase: string | null };

export interface HostProof {
	operation_id: string;
	fingerprint: string;
	previous_fingerprint?: string;
	known: boolean;
	key_only?: boolean;
	remembered?: boolean;
}

export interface VpsIssue {
	stage: string;
	code: string;
	resource: string;
	source: string;
	checked_at: number;
	expected: string | null;
	actual: string | null;
}

export interface Inspection {
	version: number;
	checked_at: number;
	docker: string;
	docker_setup?: string | null;
	engine_version?: string | null;
	compose_version?: string | null;
	running: number;
	stopped: number;
	services: { port: number; name: string | null }[];
	services_status: string;
	addresses: { address: string; network: string }[];
	addresses_known: boolean;
	http_port: number | null;
	https_port: number | null;
	proxy: string;
	ufw: string;
}

export interface Endpoint {
	ip: string;
	bind: string;
	source: string;
	https_port: number;
}

interface Https {
	proxy: string;
	status: string;
	local: string;
	rule: string;
	revision: string | null;
	publication_id: string | null;
	ip: string | null;
	bind: string | null;
	source: string | null;
	https_port: number | null;
	ca_sha256: string | null;
	deadline: number | null;
	rollback: string;
	rollback_issue: VpsIssue | null;
	issue: VpsIssue | null;
	archive_issue: VpsIssue | null;
	backup_ready: boolean;
}

export interface Approval {
	review_id: string;
	install_docker: boolean;
	https: Endpoint | null;
}
export type Selection =
	| { kind: 'diagnose' }
	| { kind: 'open_ssh'; review_id: string }
	| {
			kind: 'publish' | 'migrate' | 'renew' | 'allow' | 'cancel' | 'confirm';
			review_id: string;
			endpoint: Endpoint;
	  };

export interface Assessment {
	inspection?: Inspection | null;
	issue?: VpsIssue | null;
	problem?: string | null;
	support_id?: string | null;
	review_id?: string | null;
	actions?: string[];
}
export interface Preflight extends Assessment {
	return_issue?: 'sudo_required' | 'key_locked' | 'needs_connection' | null;
	system: string;
	free_bytes: number;
	transfer_bytes?: number | null;
	remembered: boolean;
	status?: VpsStatus | null;
}

export interface Owner {
	login: string;
	password: string;
	timezone: string;
}

export interface VpsStatus extends Assessment {
	return_issue?: Preflight['return_issue'];
	can_cancel?: boolean;
	can_reinspect?: boolean;
	verify_staging?: boolean;
	https?: Https | null;
	previous_support_id?: string | null;
	route?: string | null;
	ssh_checked?: boolean;
	ssh_restart_required?: boolean;
	workstation?: string;
	operation_id: string;
	ip: string;
	stage: 'preparing' | 'transferring' | 'checking' | 'ready' | 'paused';
	remembered: boolean;
	published: boolean;
	address?: string | null;
	invitation?: string | null;
	certificate_expires?: number | null;
	code?: string | null;
	version?: string | null;
	update_version?: string | null;
	free_bytes?: number | null;
	sent_bytes?: number | null;
	total_bytes?: number | null;
	backup_at?: string | null;
}

// Только выбор мастерской. После перезапуска всё равно нужен вход в MyWork.
export const reopenVps = () => desktopCommand('vps_reopen');

// Сеанс первой установки выбирается явно. Выход из MyWork не переводит перенос в этот режим.
export function vps(firstRun = false) {
	function session() {
		if (firstRun) return { token: null };
		const token = getToken();
		if (!token) throw new Error('denied');
		return { token };
	}

	function operation<T>(command: string, operationId: string) {
		return desktopCommand<T>(command, { ...session(), operationId });
	}

	return {
		probe: (target: SshTarget, publish: boolean, profileId?: string) =>
			desktopCommand<HostProof>('vps_probe', {
				...session(),
				...(profileId && { profileId }),
				target,
				transfer: !firstRun,
				publish
			}),
		// Rust открывает системный диалог и хранит путь. В ответе только имя файла.
		chooseKey: (id: string) => operation<string | null>('vps_choose_key', id),
		keys: (id: string) => operation<string[]>('vps_keys', id),
		check: (
			operationId: string,
			credential: Credential,
			remember: boolean,
			managedKey: boolean,
			sudoPassword: string | null,
			rememberSudo = false
		) =>
			desktopCommand<Preflight>('vps_check', {
				...session(),
				operationId,
				credential,
				remember,
				managedKey,
				...(remember && rememberSudo ? { rememberSudo: true } : {}),
				sudoPassword
			}),
		install: (operationId: string, owner: Owner | null, approval: Approval) =>
			desktopCommand<VpsStatus>('vps_install', { ...session(), operationId, owner, approval }),
		status: () => desktopCommand<VpsStatus | null>('vps_status', session()),
		connect: (id: string) => operation<void>('vps_connect', id),
		returnLocal: (id: string) => operation<void>('vps_return_local', id),
		resume: (id: string) => operation<VpsStatus | null>('vps_resume', id),
		cancel: (id: string) => operation<VpsStatus | null>('vps_cancel', id),
		forget: (id: string) => operation<VpsStatus | null>('vps_forget', id),
		https: (operationId: string, action: Selection) =>
			desktopCommand<VpsStatus>('vps_https', { ...session(), operationId, action }),
		backup: (id: string) => operation<VpsStatus>('vps_backup', id),
		verify: (id: string) => operation<VpsStatus>('vps_verify_backup', id),
		download: (id: string) => operation<boolean>('vps_download_backup', id),
		upgrade: (id: string) => operation<VpsStatus>('vps_upgrade', id),
		restart: (id: string) => operation<VpsStatus>('vps_restart', id),
		recheck: (id: string) => operation<VpsStatus>('vps_recheck', id),
		exportCertificate: (id: string) => operation<boolean>('vps_export_certificate', id)
	};
}
