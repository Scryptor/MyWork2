import type { TransferReport } from '$api/TransferReport';
import { pickFolder } from './folder.js';
import { getToken } from '#lib/api/session.js';
import { ru } from '#lib/i18n/ru.js';
import { desktopCommand } from './app.js';

export interface Workshop {
	address: string;
	name: string;
}

export interface Candidate {
	address: string;
	code: string;
	known: boolean;
	changed: boolean;
}

export interface PhoneAddress {
	ip: string;
	port: number;
}

export interface LanHttp extends PhoneAddress {
	photos_only: boolean;
}

export interface PhoneHttps extends PhoneAddress {
	custom?: { hostname: string; chain: string; key: string };
}

export interface PhoneStatus extends PhoneAddress {
	hostname: string;
	fingerprint: string | null;
}

export type NetworkStatus =
	| { mode: 'local'; problem: string | null; addresses?: string[] }
	| {
			mode: 'host';
			port: number;
			addresses: string[];
			code: string;
			discoverable: boolean;
			http?: LanHttp | null;
			phone?: PhoneStatus | null;
			phone_problem?: string | null;
	  }
	| {
			mode: 'client';
			address: string;
			code: string;
			vps_private?: boolean;
			vps_owner?: boolean;
			vps_archived?: boolean;
	  };

export const status = () => desktopCommand<NetworkStatus>('network_status');
export const setHost = (port: number | null, options?: { http: LanHttp } | { phone: PhoneHttps }) =>
	desktopCommand<NetworkStatus>('set_host', { token: getToken() ?? '', port, ...options });
export const setLanHttp = (config: LanHttp | null) =>
	desktopCommand<NetworkStatus>('set_lan_http', { token: getToken() ?? '', config });
export const setPhoneHttps = (config: PhoneHttps | null) =>
	desktopCommand<NetworkStatus>('set_phone_https', { token: getToken() ?? '', config });

export async function pickPhonePem(kind: 'chain' | 'key'): Promise<string | null> {
	const { open } = await import('@tauri-apps/plugin-dialog');
	const chosen = await open({
		title: kind === 'chain' ? ru.network.phoneChain : ru.network.phoneKey,
		directory: false,
		multiple: false,
		filters: [
			{ name: 'PEM', extensions: kind === 'chain' ? ['pem', 'crt', 'cer'] : ['pem', 'key'] }
		]
	});
	return typeof chosen === 'string' ? chosen : null;
}

export async function exportPhoneCa(): Promise<string | null> {
	const parent = await pickFolder();
	if (!parent) return null;
	return desktopCommand<string>('export_phone_ca', { token: getToken() ?? '', parent });
}

export const findWorkshops = () => desktopCommand<Workshop[]>('find_workshops');
export const inspectWorkshop = (address: string) =>
	desktopCommand<Candidate>('inspect_workshop', { address });
export const forgetWorkshop = (address: string, code: string) =>
	desktopCommand('forget_workshop', { address, code });
export const useWorkshop = (address: string, code: string) =>
	desktopCommand('use_workshop', { address, code });
export const leaveWorkshop = (forget: boolean) => desktopCommand('leave_workshop', { forget });

export async function prepareTransfer(): Promise<[string, TransferReport] | null> {
	const parent = await pickFolder();
	if (!parent) return null;
	return desktopCommand<[string, TransferReport]>('prepare_transfer', {
		parent,
		token: getToken() ?? ''
	});
}
