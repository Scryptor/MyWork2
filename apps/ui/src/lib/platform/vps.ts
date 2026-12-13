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
	known: boolean;
	key_only?: boolean;
	remembered?: boolean;
}

export interface Preflight {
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

export interface VpsStatus {
	operation_id: string;
	ip: string;
	stage: 'preparing' | 'transferring' | 'checking' | 'ready' | 'paused';
	remembered: boolean;
	published: boolean;
	address?: string | null;
	invitation?: string | null;
	code?: string | null;
	version?: string | null;
	update_version?: string | null;
	free_bytes?: number | null;
	sent_bytes?: number | null;
	total_bytes?: number | null;
	backup_at?: string | null;
	problem?: string | null;
}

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
			sudoPassword: string | null
		) =>
			desktopCommand<Preflight>('vps_check', {
				...session(),
				operationId,
				credential,
				remember,
				managedKey,
				sudoPassword
			}),
		install: (operationId: string, owner: Owner | null) =>
			desktopCommand<VpsStatus>('vps_install', { ...session(), operationId, owner }),
		status: () => desktopCommand<VpsStatus | null>('vps_status', session()),
		connect: (id: string) => operation<void>('vps_connect', id),
		returnLocal: (id: string) => operation<void>('vps_return_local', id),
		resume: (id: string) => operation<VpsStatus | null>('vps_resume', id),
		cancel: (id: string) => operation<VpsStatus | null>('vps_cancel', id),
		forget: (id: string) => operation<VpsStatus | null>('vps_forget', id),
		publish: (id: string) => operation<VpsStatus>('vps_publish', id),
		backup: (id: string) => operation<VpsStatus>('vps_backup', id),
		verify: (id: string) => operation<VpsStatus>('vps_verify_backup', id),
		download: (id: string) => operation<boolean>('vps_download_backup', id),
		upgrade: (id: string) => operation<VpsStatus>('vps_upgrade', id),
		restart: (id: string) => operation<VpsStatus>('vps_restart', id),
		recheck: (id: string) => operation<VpsStatus>('vps_recheck', id),
		exportCertificate: (id: string) => operation<boolean>('vps_export_certificate', id)
	};
}
