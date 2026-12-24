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
	vps: boolean;
}

export interface DesktopPairing {
	id: string;
	pin: string;
	ttl_seconds: number;
}

export interface PortRequest {
	host: number;
	phone: (PhoneAddress & { secure: boolean }) | null;
}

export interface AvailablePorts {
	host: number;
	phone: number | null;
}

export const checkNetworkPorts = (request: PortRequest) =>
	desktopCommand<AvailablePorts>('check_network_ports', { token: getToken() ?? '', request });
export const startDesktopPairing = () =>
	desktopCommand<DesktopPairing>('start_desktop_pairing', { token: getToken() ?? '' });
export const desktopPairingActive = (id: string) =>
	desktopCommand<boolean>('desktop_pairing_active', { token: getToken() ?? '', id });
export const cancelDesktopPairing = (id: string) =>
	desktopCommand('cancel_desktop_pairing', { token: getToken() ?? '', id });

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
	| { mode: 'local'; problem: string | null; addresses?: string[]; saved_vps?: string | null }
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
export type WorkshopProof = { pin: string } | { manual: true };
export const useWorkshop = (address: string, code: string, proof?: WorkshopProof) =>
	desktopCommand('use_workshop', { address, code, ...proof });
export const leaveWorkshop = (forget: boolean) => desktopCommand('leave_workshop', { forget });

export async function prepareTransfer(): Promise<[string, TransferReport] | null> {
	const parent = await pickFolder();
	if (!parent) return null;
	return desktopCommand<[string, TransferReport]>('prepare_transfer', {
		parent,
		token: getToken() ?? ''
	});
}

// Локальная настройка хоста. Путь к ZIP и адрес открытия определяет сама программа.
export interface DiagnosticAdapter {
	ip: string;
	mask: string;
	interface_id: number[] | null;
}

export interface DiagnosticConfig {
	adapter: DiagnosticAdapter | null;
	port: number;
	receive: boolean;
	share: boolean;
}

export interface DiagnosticStatus {
	adapters: DiagnosticAdapter[];
	config: DiagnosticConfig;
	receive_address: string | null;
	page_url: string | null;
	code: string;
	fingerprint: string;
	problem: string | null;
	package: { version: string; sha256: string; size: number; signed: boolean } | null;
	package_problem: string | null;
}

export async function diagnosticsStatus(): Promise<DiagnosticStatus> {
	// Пока хост отвечал, в другом окне могла завершиться установка.
	let installed: DiagnosticKit | undefined;
	const unsubscribe = onDiagnosticsKitUpdated((kit) => {
		installed = kit;
	});
	try {
		const value = await desktopCommand<DiagnosticStatus>('diagnostics_status', {
			token: getToken() ?? ''
		});
		return installed ? { ...value, package: installed, package_problem: null } : value;
	} finally {
		unsubscribe();
	}
}
export const configureDiagnostics = (config: DiagnosticConfig) =>
	desktopCommand<DiagnosticStatus>('configure_diagnostics', { token: getToken() ?? '', config });
export const installDiagnosticsPackage = () =>
	desktopCommand<DiagnosticStatus | null>('install_diagnostics_package', {
		token: getToken() ?? ''
	});
export const openDiagnosticsPage = () =>
	desktopCommand('open_diagnostics_page', { token: getToken() ?? '' });

// Комплект принадлежит рабочему месту и доступен без включения локальной раздачи.
export type DiagnosticKit = NonNullable<DiagnosticStatus['package']>;
export const diagnosticsKit = () => desktopCommand<DiagnosticKit | null>('diagnostics_kit');
export const exportDiagnosticsKit = (unpack: boolean) =>
	desktopCommand<string | null>('export_diagnostics_kit', { unpack });
// Установка продолжается при смене вкладки. Открытым окнам передаём
// только сведения о комплекте, без адресов и параметров сети.
const kitListeners = new Set<(kit: DiagnosticKit) => void>();

export function onDiagnosticsKitUpdated(listener: (kit: DiagnosticKit) => void) {
	kitListeners.add(listener);
	return () => {
		kitListeners.delete(listener);
	};
}

export async function updateDiagnosticsKit() {
	const installed = await desktopCommand<DiagnosticKit>('update_diagnostics_kit');
	for (const listener of kitListeners) listener(installed);
	return installed;
}
