import { getToken } from '#lib/api/session.js';
import { desktopCommand } from './app.js';

export interface Release {
	version: string;
	notes: string;
	url: string;
	size: number | null;
}

export interface UpdateStatus {
	current: string;
	platform: 'windows' | 'macos' | 'linux';
	mode: 'local' | 'host' | 'client';
	manual: string | null;
	installed: Release | null;
	interrupted: string | null;
	history: Release[];
}

export interface UpdateProgress {
	received: number;
	total: number | null;
}

const RELEASES = 'https://github.com/Scryptor/MyWork2/releases';

/** Открываем только страницу версии в репозитории программы. Адрес загрузки выбирает оболочка. */
export function releasePage(url?: string): string {
	return url && /^https:\/\/github\.com\/Scryptor\/MyWork2\/releases\/tag\/v?\d[\w.+-]*$/i.test(url)
		? url
		: RELEASES;
}

export const updateStatus = () => desktopCommand<UpdateStatus>('update_status');
export const checkUpdate = (preview: boolean) =>
	desktopCommand<(Release & { ready: boolean }) | null>('check_update', { preview });
export const downloadUpdate = (version: string) => desktopCommand('download_update', { version });
export const updateProgress = () => desktopCommand<UpdateProgress>('update_progress');
export const installUpdate = (version: string, mode: UpdateStatus['mode']) =>
	desktopCommand('install_update', { version, mode, token: getToken() ?? '' });
export const prepareManualUpdate = (mode: UpdateStatus['mode']) =>
	desktopCommand<string | null>('prepare_manual_update', { mode, token: getToken() ?? '' });
