import type { Assessment, Endpoint, Inspection, Selection, VpsStatus } from '#lib/platform/vps.js';
import { errorCode } from './errors.js';
import { privateIPv4 } from '#lib/mobile/transport.js';

export function validIp(ip: string) {
	const parts = ip.split('.');
	return (
		parts.length === 4 &&
		parts.every((part) => /^(0|[1-9]\d{0,2})$/.test(part) && Number(part) <= 255) &&
		parts[0] !== '0' &&
		parts[0] !== '127' &&
		Number(parts[0]) < 224 &&
		!ip.startsWith('169.254.')
	);
}

function addressNumber(value: string) {
	return value.split('.').reduce((n, part) => n * 256 + Number(part), 0);
}

// Ввод без маски обозначает один компьютер. Открытый доступ выбирают отдельно.
function network(value: string) {
	const parts = value.trim().split('/');
	const ip = parts[0]!;
	const mask = parts[1] ?? '32';
	if (!validIp(ip) || parts.length > 2 || !/^([1-9]|[12]\d|3[0-2])$/.test(mask)) return null;
	return addressNumber(ip) % 2 ** (32 - Number(mask)) === 0 ? ip + '/' + mask : null;
}

export function portValid(port: number | null): port is number {
	return (
		port !== null && Number.isInteger(port) && (port === 8443 || (port >= 18443 && port <= 18452))
	);
}

function supported(check: Inspection | null | undefined): check is Inspection {
	const port = check?.http_port;
	return (
		check?.version === 1 &&
		Array.isArray(check.services) &&
		Array.isArray(check.addresses) &&
		!!port &&
		Number.isInteger(port) &&
		(port === 8080 || (port >= 18080 && port <= 18089)) &&
		(check.https_port === null || portValid(check.https_port)) &&
		['none', 'container', 'legacy'].includes(check.proxy)
	);
}
export function reviewed(result: Assessment) {
	return (
		!!result.review_id && /^[a-f0-9]{32}$/.test(result.review_id) && Array.isArray(result.actions)
	);
}
export function installable(result: Assessment) {
	const check = result.inspection;
	return (
		!result.problem &&
		!result.issue &&
		supported(check) &&
		check.proxy === 'none' &&
		check.docker_setup == null &&
		reviewed(result) &&
		result.actions?.every((a) => a === 'install' || a === 'publish') === true &&
		['compatible', 'missing'].includes(check.docker) &&
		result.actions!.includes('install')
	);
}

export function canPublish(result: Assessment) {
	const check = result.inspection;
	return (
		supported(check) &&
		check.addresses_known &&
		check.services_status === 'checked' &&
		portValid(check.https_port) &&
		check.addresses.some((a) => validIp(a.address))
	);
}

export class AddressChoice {
	readonly choices: Inspection['addresses'];
	readonly port: number;
	readonly ip: string;
	bind = $state<string | null>(null);
	source = $state('');
	all = $state(false);
	readonly allowed = $derived(this.all ? '0.0.0.0/0' : network(this.source));
	readonly endpoint = $derived.by<Endpoint | null>(() =>
		this.bind && this.allowed && portValid(this.port)
			? { ip: this.ip, bind: this.bind, source: this.allowed, https_port: this.port }
			: null
	);
	constructor(ip: string, check: Inspection) {
		this.ip = ip;
		this.port = check.https_port!;
		this.choices = check.addresses.filter((a) => validIp(a.address));
		if (this.choices.some((a) => a.address === ip)) this.select(ip);
		else if (this.choices.length === 1) this.select(this.choices[0]!.address);
	}
	select(value: string | null) {
		this.bind = value;
		this.all = false;
		const found = this.choices.filter((a) => a.address === value);
		const suggested = found[0]?.network;
		this.source = '';
		if (
			!value ||
			!privateIPv4(value) ||
			found.length !== 1 ||
			!suggested ||
			network(suggested) !== suggested
		)
			return;
		const [base, bits] = suggested.split('/');
		const offset = addressNumber(value) - addressNumber(base!);
		if (offset >= 0 && offset < 2 ** (32 - Number(bits))) this.source = suggested;
	}
}

export function knownActions(actions: string[]) {
	return (
		Array.isArray(actions) &&
		actions.every((a) =>
			[
				'diagnose',
				'open_ssh',
				'publish',
				'migrate',
				'renew',
				'allow',
				'cancel',
				'confirm'
			].includes(a)
		)
	);
}
export function permitted(status: VpsStatus) {
	const i = status.issue;
	if (
		status.problem &&
		[
			'wrong_server',
			'host_changed',
			'host_unknown',
			'denied',
			'occupied',
			'unknown',
			'retry',
			'status_unknown',
			'outdated'
		].includes(errorCode(status.problem)) &&
		!(status.problem === 'occupied' && i?.stage === 'port' && i.resource === 'https')
	)
		return false;
	if (
		i &&
		![
			'tcp',
			'tls',
			'http',
			'port',
			'publish',
			'diagnose',
			'open_ssh',
			'renew',
			'allow',
			'cancel',
			'confirm',
			'migrate',
			'proxy_image',
			'proxy',
			'certificate',
			'https_local',
			'ufw',
			'backup',
			'rollback',
			'approval',
			'disk',
			'install',
			'transfer',
			'prepare',
			'activate'
		].includes(i.stage)
	)
		return false;
	const check = status.inspection;
	// У действующего профиля после перезапуска или создания копии
	// нет свежего осмотра. Права на обслуживание проверяет Tauri.
	return (
		(check == null || (supported(check) && check.docker === 'compatible')) &&
		Array.isArray(status.actions) &&
		status.actions.includes('diagnose') &&
		knownActions(status.actions)
	);
}

export function canInvite(status: VpsStatus, now = Date.now()) {
	const h = status.https;
	return (
		permitted(status) &&
		(status.certificate_expires == null || status.certificate_expires * 1000 > now) &&
		supported(status.inspection) &&
		status.published &&
		status.workstation === 'ok' &&
		h?.local === 'ok' &&
		h.status === 'confirmed' &&
		h.proxy === status.inspection.proxy &&
		h.https_port === status.inspection.https_port &&
		h.ip === status.ip &&
		portValid(h.https_port) &&
		status.address === h.ip + ':' + h.https_port
	);
}

export type ChangeKind = Exclude<Selection['kind'], 'diagnose'>;
export function savedEndpoint(status: VpsStatus): Endpoint | null {
	const h = status.https;
	if (!h || h.ip !== status.ip || !h.bind || !h.source || !portValid(h.https_port)) return null;
	return { ip: h.ip, bind: h.bind, source: h.source, https_port: h.https_port };
}

export function mayChange(status: VpsStatus, kind: ChangeKind, now = Date.now()) {
	if (
		!permitted(status) ||
		!supported(status.inspection) ||
		!reviewed(status) ||
		!status.ssh_checked ||
		!status.actions?.includes(kind)
	)
		return false;
	if (kind === 'open_ssh') return status.route === 'https';
	const h = status.https;
	const check = status.inspection;
	if (
		!h ||
		!h.revision ||
		!/^[a-f0-9]{64}$/.test(h.revision) ||
		h.proxy !== check.proxy ||
		(h.deadline != null && h.deadline * 1000 <= now)
	)
		return false;
	if (kind === 'publish') return h.proxy === 'none' && h.status === 'off' && canPublish(status);
	const endpoint = savedEndpoint(status);
	if (
		!endpoint ||
		h.https_port !== check.https_port ||
		!h.ca_sha256 ||
		!/^[a-f0-9]{64}$/.test(h.ca_sha256)
	)
		return false;
	if (
		(kind === 'allow' || kind === 'confirm') &&
		(!canPublish(status) ||
			!validIp(endpoint.bind) ||
			!check.addresses.some((a) => a.address === endpoint.bind) ||
			(endpoint.source !== '0.0.0.0/0' && network(endpoint.source) !== endpoint.source))
	)
		return false;
	if (
		h.status === 'pending' &&
		(h.proxy !== 'container' || !h.publication_id || !/^[a-f0-9]{32}$/.test(h.publication_id))
	)
		return false;
	switch (kind) {
		case 'migrate':
			return h.proxy === 'legacy' && h.backup_ready && canInvite(status) && canPublish(status);
		case 'renew':
			return (
				h.status === 'confirmed' &&
				['legacy', 'container'].includes(h.proxy) &&
				(h.local === 'ok' ||
					(h.local === 'failed' && h.issue?.stage === 'certificate' && h.issue.code === 'expired'))
			);
		case 'allow':
			return (
				h.status === 'pending' &&
				h.local === 'ok' &&
				h.rule === 'available' &&
				check.ufw === 'active' &&
				status.workstation === 'failed' &&
				status.issue?.stage === 'tcp' &&
				status.issue.source === 'workstation' &&
				status.issue.resource === endpoint.ip + ':' + endpoint.https_port &&
				['refused', 'timeout', 'unreachable'].includes(status.issue.code)
			);
		case 'cancel':
			return h.status === 'pending' && h.proxy === 'container';
		case 'confirm':
			return h.status === 'pending' && h.local === 'ok' && status.workstation === 'ok';
	}
}
