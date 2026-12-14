import type { MobileTarget } from '$api/MobileTarget';
import type { LanHttp, NetworkStatus, PhoneStatus } from '#lib/platform/network.js';
import { privateIPv4 } from './transport.js';
import qrcode from 'qrcode-generator';

export function lanIps(addresses: string[]): string[] {
	return [...new Set(addresses.map((address) => address.split(':')[0]!).filter(privateIPv4))];
}

export function phoneOrigin(endpoint: LanHttp | PhoneStatus): string {
	if ('photos_only' in endpoint)
		return 'http://' + endpoint.ip + (endpoint.port === 80 ? '' : ':' + endpoint.port);
	return 'https://' + endpoint.hostname + (endpoint.port === 443 ? '' : ':' + endpoint.port);
}

export function configuredOrigin(
	connection: NetworkStatus | string,
	kind: MobileTarget['kind']
): string | null {
	if (typeof connection === 'string' || connection.mode !== 'host') return null;
	const http = kind === 'login' && connection.http?.photos_only ? null : connection.http;
	const endpoint = connection.phone ?? http;
	if (!endpoint || !lanIps(connection.addresses).includes(endpoint.ip)) return null;
	return phoneOrigin(endpoint).toLowerCase();
}

// У окна Tauri адрес локальный даже при подключении к серверу. На телефоне нужен сетевой адрес.
export function addresses(
	connection: NetworkStatus | string,
	kind: MobileTarget['kind'] = 'login'
): string[] {
	if (typeof connection !== 'string' && connection.mode === 'client' && connection.vps_private)
		return [];
	const candidates =
		typeof connection === 'string'
			? [connection]
			: connection.mode === 'local'
				? []
				: (connection.mode === 'host' ? connection.addresses : [connection.address]).map(
						(host) => 'https://' + host
					);
	const configured = configuredOrigin(connection, kind);
	if (configured) candidates.unshift(configured);
	const valid = new Set<string>();
	for (const candidate of candidates) {
		try {
			const url = new URL(candidate);
			const host = url.hostname.replace(/\.$/, '');
			if (
				(url.protocol !== 'https:' && !(url.protocol === 'http:' && privateIPv4(host))) ||
				url.port === '0' ||
				url.username ||
				url.password ||
				url.pathname !== '/' ||
				url.search ||
				url.hash ||
				/^(127\.|0\.0\.0\.0$|\[::1?\]$|\[::ffff:7f)/.test(host) ||
				host === 'localhost' ||
				host.endsWith('.localhost')
			)
				continue;
			valid.add(url.origin);
		} catch {
			/* Пропускаем некорректный адрес интерфейса. */
		}
	}
	return [...valid];
}

export function mobileLink(origin: string, target: MobileTarget, code: string): string {
	const page = target.kind === 'login' ? 'pair' : 'capture';
	return origin + '/' + page + '#' + code;
}

// Светлое поле шириной в четыре модуля обязательно, в том числе в тёмной теме.
export function qrRows(link: string): string[] {
	const qr = qrcode(0, 'M');
	qr.addData(link, 'Byte');
	qr.make();
	const length = qr.getModuleCount() + 8;
	return Array.from({ length }, (_, y) =>
		Array.from({ length }, (_, x) =>
			y >= 4 && y < length - 4 && x >= 4 && x < length - 4 && qr.isDark(y - 4, x - 4) ? '1' : '0'
		).join('')
	);
}
