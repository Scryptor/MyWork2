import { onSessionReset, settleQueues } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import {
	vps,
	type Credential,
	type HostProof,
	type Preflight,
	type VpsStatus
} from '#lib/platform/vps.js';
import { errorCode, vpsError } from './errors.js';

const t = ru.vps;

function validIp(ip: string) {
	const parts = ip.split('.');
	return (
		parts.length === 4 &&
		parts.every((part) => /^(0|[1-9]\d{0,2})$/.test(part) && Number(part) <= 255) &&
		parts[0] !== '0' &&
		parts[0] !== '127' &&
		Number(parts[0]) < 224
	);
}

function validZone(zone: string) {
	try {
		new Intl.DateTimeFormat('ru', { timeZone: zone });
		return !/^[+-]/.test(zone);
	} catch {
		return false;
	}
}

export class WizardState {
	readonly firstRun: boolean;
	private readonly bridge;
	private readonly oncancel;
	private readonly profile;
	private readonly onconfigured;
	private alive = true;
	private readonly unsubscribe;

	ip = $state('');
	login = $state('');
	port = $state('22');
	remember = $state(true);
	publish = $state(true);
	method = $state<'password' | 'key'>('password');
	password = $state('');
	managedKey = $state(false);
	keyFile = $state('');
	keys = $state.raw<string[]>([]);
	agentKey = $state('');
	useSaved = $state(false);
	needPassphrase = $state(false);
	passphrase = $state('');
	needSudo = $state(false);
	sudoPassword = $state('');
	ownerLogin = $state('');
	ownerPassword = $state('');
	timezone = $state(Intl.DateTimeFormat().resolvedOptions().timeZone);
	proof = $state.raw<HostProof>();
	confirmed = $state(false);
	askPassword = $state(false);
	report = $state.raw<Preflight>();
	status = $state.raw<VpsStatus>();
	busy = $state('');
	error = $state('');

	readonly validIp = $derived(validIp(this.ip.trim()));
	readonly validLogin = $derived(
		/^[^\s\p{Cc}]+$/u.test(this.login.trim()) &&
			new TextEncoder().encode(this.login.trim()).length <= 128
	);
	readonly validPort = $derived(
		/^\d{1,5}$/.test(this.port) && Number(this.port) > 0 && Number(this.port) <= 65535
	);
	readonly validZone = $derived(validZone(this.timezone.trim()));
	readonly validPassword = $derived([...this.ownerPassword].length >= 4);
	readonly validOwner = $derived(!!this.ownerLogin.trim() && this.validPassword && this.validZone);
	readonly validTarget = $derived(this.validIp && this.validLogin && this.validPort);
	readonly canCheck = $derived(
		(this.useSaved ||
			(this.method === 'password' ? !!this.password : !!(this.keyFile || this.agentKey))) &&
			(!this.needPassphrase || !!this.passphrase) &&
			(!this.needSudo || !!this.sudoPassword)
	);

	constructor(
		firstRun: boolean,
		oncancel: () => void,
		profile?: VpsStatus,
		onconfigured?: (status: VpsStatus) => void,
		initialIp = ''
	) {
		this.firstRun = firstRun;
		this.oncancel = oncancel;
		this.profile = profile;
		this.onconfigured = onconfigured;
		this.ip = profile?.ip ?? initialIp;
		if (profile) this.publish = profile.published;
		this.bridge = vps(firstRun);
		this.unsubscribe = onSessionReset(() => {
			this.dispose();
			this.oncancel();
		});
	}

	private clearSecrets() {
		this.password = '';
		this.passphrase = '';
		this.sudoPassword = '';
		this.ownerPassword = '';
	}

	private resetCredential() {
		this.clearSecrets();
		this.keys = [];
		this.keyFile = '';
		this.agentKey = '';
		this.needPassphrase = false;
		this.needSudo = false;
		this.useSaved = false;
		this.managedKey = false;
	}

	dispose() {
		this.alive = false;
		this.clearSecrets();
		this.unsubscribe();
	}

	chooseMethod(method: 'password' | 'key') {
		this.resetCredential();
		this.error = '';
		this.method = method;
	}

	chooseSaved(saved: boolean) {
		this.resetCredential();
		this.error = '';
		this.useSaved = saved;
	}

	private async run(label: string, operation: () => Promise<void>) {
		if (!this.alive || this.busy) return;
		this.busy = label;
		this.error = '';
		try {
			await operation();
		} catch (error) {
			if (!this.alive) return;
			const code = errorCode(error);
			if (code === 'denied' || code === 'host_changed' || code === 'host_unknown') {
				this.resetCredential();
				this.report = undefined;
				this.proof = undefined;
			}
			this.error = vpsError(code);
		} finally {
			this.busy = '';
		}
	}

	probe() {
		if (!this.validTarget || this.proof) return;
		return this.run(t.probing, async () => {
			const proof = await this.bridge.probe(
				{ ip: this.ip.trim(), login: this.login.trim(), port: Number(this.port) },
				this.publish,
				this.profile?.operation_id
			);
			if (!this.alive) return;
			this.proof = proof;
			this.confirmed = proof.known;
			this.askPassword = !this.password;
			if (proof.key_only) this.chooseMethod('key');
			if (proof.known && this.method === 'password' && this.password) {
				await this.inspect();
			} else if (proof.known && proof.remembered && this.method === 'password') {
				this.useSaved = true;
			}
		});
	}

	selectFile() {
		const proof = this.proof;
		if (!proof) return;
		return this.run(t.selectKey, async () => {
			const file = await this.bridge.chooseKey(proof.operation_id);
			if (!file || !this.alive) return;
			this.resetCredential();
			if (/\.pub$/i.test(file)) throw new Error('key_public');
			this.keyFile = file;
		});
	}

	listKeys() {
		const proof = this.proof;
		if (!proof) return;
		return this.run(t.agent, async () => {
			const keys = await this.bridge.keys(proof.operation_id);
			if (!keys.length) throw new Error('agent_unavailable');
			this.keys = keys;
		});
	}

	selectAgentKey(fingerprint: string) {
		this.resetCredential();
		this.error = '';
		this.agentKey = fingerprint;
	}

	check() {
		return this.run(t.checking, () => this.inspect());
	}

	private async inspect() {
		const proof = this.proof;
		if (!proof || !this.canCheck || this.report) return;
		this.confirmed = true;
		this.busy = t.checking;
		const credential: Credential = this.useSaved
			? { method: 'saved', passphrase: this.passphrase || null }
			: this.method === 'password'
				? { method: 'password', password: this.password }
				: this.agentKey
					? { method: 'agent', fingerprint: this.agentKey }
					: { method: 'key_file', passphrase: this.passphrase || null };
		try {
			const report = await this.bridge.check(
				proof.operation_id,
				credential,
				this.remember,
				credential.method === 'password' && this.remember && this.managedKey,
				this.sudoPassword || null
			);
			if (!this.alive) return;
			this.clearSecrets();
			if (this.profile) {
				if (
					!report.status ||
					report.status.ip !== this.profile.ip ||
					report.status.operation_id !== this.profile.operation_id
				)
					throw new Error('wrong_server');
				this.onconfigured?.(report.status);
			} else this.report = report;
		} catch (error) {
			switch (errorCode(error)) {
				case 'key_only':
					this.chooseMethod('key');
					this.proof = { ...proof, key_only: true };
					return;
				case 'key_locked':
					this.passphrase = '';
					this.needPassphrase = true;
					break;
				case 'sudo_required':
				case 'sudo_denied':
					this.sudoPassword = '';
					this.needSudo = true;
					break;
				case 'password_rejected':
					this.password = '';
					this.askPassword = true;
					this.useSaved = false;
					break;
			}
			throw error;
		}
	}

	cancel(edit = false) {
		return this.run(ru.common.cancel, async () => {
			this.resetCredential();
			if (this.proof) await this.bridge.cancel(this.proof.operation_id);
			this.report = undefined;
			this.proof = undefined;
			this.confirmed = false;
			if (!edit && this.alive) this.oncancel();
		});
	}

	install() {
		const proof = this.proof;
		if (!proof || !this.report || (this.firstRun && !this.validOwner)) return;
		return this.run(t.installing, async () => {
			if (!this.firstRun && !(await settleQueues())) {
				this.error = ru.network.unsaved;
				return;
			}
			if (!this.alive) return;
			const owner = this.firstRun
				? {
						login: this.ownerLogin.trim(),
						password: this.ownerPassword,
						timezone: this.timezone.trim()
					}
				: null;
			this.clearSecrets();
			try {
				this.status = await this.bridge.install(proof.operation_id, owner);
			} catch (error) {
				// После потери ответа сверяем задание, не запускаем перенос второй раз.
				if (!this.alive || errorCode(error) === 'denied') throw error;
				const current = await this.bridge.status().catch(() => null);
				if (current?.operation_id !== proof.operation_id) throw error;
				this.status = current;
			}
			if (this.alive) this.onconfigured?.(this.status);
		});
	}
}
