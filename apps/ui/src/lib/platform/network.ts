import type { TransferReport } from '$api/TransferReport';
import { pickFolder } from './folder.js';
import { getToken } from '#lib/api/session.js';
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

export type NetworkStatus =
	| { mode: 'local'; problem: string | null }
	| { mode: 'host'; port: number; addresses: string[]; code: string; discoverable: boolean }
	| { mode: 'client'; address: string; code: string };

export const status = () => desktopCommand<NetworkStatus>('network_status');
export const setHost = (port: number | null) =>
	desktopCommand<NetworkStatus>('set_host', { token: getToken() ?? '', port });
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
