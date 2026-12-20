import { onSupportReset, operationOf, trace } from '#lib/support/journal.js';
import { AddressChoice, validIp, canPublish, installable } from './access.svelte.js';
import { settleQueues } from '#lib/app/session-reset.js';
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
	choice = $state.raw<AddressChoice>();
	docker = $state(false);
	attempt = $state<string>();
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
	rememberSudo = $state(false);
	ownerLogin = $state('');
	ownerPassword = $state('');
	timezone = $state(Intl.DateTimeFormat().resolvedOptions().timeZone);
	proof = $state.raw<HostProof>();
	confirmed = $state(false);
	newKeyChecked = $state(false);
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
		(!this.proof?.previous_fingerprint || this.newKeyChecked) &&
			(this.useSaved ||
				(this.method === 'password' ? !!this.password : !!(this.keyFile || this.agentKey))) &&
			(!this.needPassphrase || !!this.passphrase) &&
			(!this.needSudo || !!this.sudoPassword)
	);

	readonly ready = $derived(!!this.report && installable(this.report));
	readonly offer = $derived(
		this.ready && this.report?.actions?.includes('publish') && canPublish(this.report)
	);
	readonly needsDocker = $derived(this.report?.inspection?.docker === 'missing');
	readonly canInstall = $derived.by(
		() =>
			this.ready &&
			(!this.choice || !!this.choice.endpoint) &&
			(!this.needsDocker || this.docker) &&
			(!this.firstRun || this.validOwner)
	);

	note(message: string, failed = false) {
		if (this.alive)
			trace('vps', message, failed, this.report?.support_id ?? this.proof?.operation_id);
	}
	chooseHttps() {
		if (!this.offer || this.busy) return;
		this.choice = new AddressChoice(this.ip.trim(), this.report!.inspection!);
		this.note('Открыта настройка HTTPS · ' + this.choice.ip + ':' + this.choice.port);
	}
	leaveHttps() {
		if (this.choice) this.note('Настройка HTTPS закрыта до отправки');
		this.choice = undefined;
	}
	retryCheck() {
		if (this.busy) return;
		this.report = undefined;
		this.choice = undefined;
		this.askPassword = true;
		this.docker = false;
		this.attempt = undefined;
		this.error = '';
	}

	constructor(
		firstRun: boolean,
		oncancel: () => void,
		profile?: VpsStatus,
		onconfigured?: (status: VpsStatus) => void,
		initialIp = '',
		private readonly ondenied?: () => void,
		private readonly ontrustlost?: (problem: string, attempt?: string) => void
	) {
		this.firstRun = firstRun;
		this.oncancel = oncancel;
		this.profile = profile;
		this.onconfigured = onconfigured;
		this.ip = profile?.ip ?? initialIp;
		this.bridge = vps(firstRun);
		this.unsubscribe = onSupportReset(() => {
			this.dispose();
			this.oncancel();
		});
	}

	private clearSecrets() {
		this.password = '';
		this.passphrase = '';
		this.sudoPassword = '';
		this.rememberSudo = false;
		this.ownerPassword = '';
	}

	chooseRemember(remember: boolean) {
		this.remember = remember;
		if (!remember) this.chooseManagedKey(false);
	}

	chooseManagedKey(managed: boolean) {
		this.managedKey = managed;
		this.rememberSudo = false;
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
		this.report = undefined;
		this.proof = undefined;
		this.status = undefined;
		this.error = '';
		this.choice = undefined;
		this.resetCredential();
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
		this.attempt = undefined;
		this.error = '';
		try {
			await operation();
		} catch (error) {
			if (!this.alive) return;
			const code = errorCode(error);
			this.attempt = operationOf(error);
			if (code === 'denied') this.ondenied?.();
			if (code === 'host_changed' || code === 'host_unknown' || code === 'wrong_server')
				this.ontrustlost?.(code, this.attempt);
			if (code === 'denied' || code === 'host_changed' || code === 'host_unknown') {
				this.resetCredential();
				this.docker = false;
				this.choice = undefined;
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
				this.profile?.published ?? false,
				this.profile?.operation_id
			);
			if (!this.alive) return;
			this.proof = proof;
			this.newKeyChecked = false;
			this.confirmed = proof.known && !proof.previous_fingerprint;
			this.askPassword = !this.password;
			if (proof.key_only) this.chooseMethod('key');
			if (this.confirmed && this.method === 'password' && this.password) {
				await this.inspect();
			} else if (this.confirmed && proof.remembered && this.method === 'password') {
				this.useSaved = true;
			}
		});
	}

	selectFile() {
		const proof = this.proof;
		if (!proof) return;
		return this.run(t.selectKey, async () => {
			// При открытии окна выбора Tauri сразу забывает предыдущий файл.
			if (this.keyFile) this.resetCredential();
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
				this.sudoPassword || null,
				this.rememberSudo &&
					(this.needSudo || (credential.method === 'password' && this.managedKey))
			);
			if (!this.alive) return;
			this.clearSecrets();
			if (!this.profile && !report.problem && report.status) {
				if (
					report.status.operation_id !== proof.operation_id ||
					report.status.ip !== this.ip.trim()
				)
					throw new Error('wrong_server');
				this.status = report.return_issue
					? { ...report.status, return_issue: report.return_issue }
					: report.status;
				this.onconfigured?.(this.status);
				return;
			}
			if (
				report.problem ||
				(report.issue && !report.status) ||
				(!this.profile && !installable(report))
			) {
				this.report = report;
				return;
			}
			if (this.profile) {
				if (
					!report.status ||
					report.status.ip !== this.profile.ip ||
					report.status.operation_id !== this.profile.operation_id
				)
					throw new Error('wrong_server');
				this.onconfigured?.(
					report.return_issue
						? { ...report.status, return_issue: report.return_issue }
						: report.status
				);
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
					trace(
						'vps',
						'Вход по SSH подтверждён · ' +
							credential.method +
							' · требуется подтверждение прав sudo',
						false,
						operationOf(error)
					);
					this.sudoPassword = '';
					this.needSudo = true;
					break;
				case 'password_rejected':
					this.password = '';
					this.sudoPassword = '';
					this.rememberSudo = false;
					this.needSudo = false;
					this.askPassword = true;
					this.useSaved = false;
					break;
			}
			throw error;
		}
	}

	cancel(edit = false) {
		return this.run(ru.common.cancel, async () => {
			this.note(
				edit ? 'Изменение параметров подключения SSH' : 'Мастер настройки VPS закрыт до установки'
			);
			if (this.choice) this.note('Настройка HTTPS закрыта до отправки');
			this.resetCredential();
			if (this.proof) {
				try {
					await this.bridge.cancel(this.proof.operation_id);
				} catch (error) {
					if (edit || !this.profile) throw error;
					this.note('Не удалось закрыть черновик подключения SSH · ' + errorCode(error), true);
				}
			}
			this.report = undefined;
			this.proof = undefined;
			this.confirmed = false;
			this.docker = false;
			this.choice = undefined;
			if (!edit && this.alive) this.oncancel();
		});
	}

	install() {
		const proof = this.proof;
		const report = this.report;
		if (!proof || !report?.review_id || !this.canInstall) return;
		const approval = {
			review_id: report.review_id,
			install_docker: this.docker,
			https: this.choice?.endpoint ?? null
		};
		return this.run(t.installing, async () => {
			if (!this.firstRun && !(await settleQueues())) {
				this.error = ru.network.unsaved;
				this.note('Перенос не начат · ' + this.error, true);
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
				this.note(
					(this.firstRun ? 'Установка на VPS' : 'Перенос на VPS') +
						' · ' +
						(approval.https ? 'HTTPS · ' + JSON.stringify(approval.https) : 'только SSH') +
						' · установить Docker=' +
						this.docker
				);
				const result = await this.bridge.install(proof.operation_id, owner, approval);
				if (!this.alive) return;
				if (result?.operation_id !== proof.operation_id || result.ip !== this.ip.trim())
					throw new Error('wrong_server');
				this.status = result;
			} catch (error) {
				// После потери ответа сверяем задание, не запускаем перенос второй раз.
				if (!this.alive || errorCode(error) === 'denied') throw error;
				const current = await this.bridge.status().catch(() => null);
				if (!this.alive) return;
				if (current?.operation_id !== proof.operation_id || current.ip !== this.ip.trim()) {
					this.report = undefined;
					this.proof = undefined;
					this.choice = undefined;
					this.docker = false;
					throw error;
				}
				this.status = current;
			}
			if (this.alive) this.onconfigured?.(this.status);
		});
	}
}
