import type { LabelCatalog } from '$api/LabelCatalog';
import type { LabelPrinter } from '$api/LabelPrinter';
import type { LabelProfile } from '$api/LabelProfile';
import type { LabelPurpose } from '$api/LabelPurpose';
import type { LabelService } from '$api/LabelService';
import type { LabelJob } from '$api/LabelJob';
import type { VersionedId } from '$api/VersionedId';
import { ApiError, currentSessionToken, errorReason } from '#lib/api/client.js';
import {
	labelPrinters,
	labelChallenge,
	localLabelPrinter,
	submitLabel,
	labelServiceTicket
} from '#lib/api/labels.js';
import { SvelteMap } from 'svelte/reactivity';
import { onSessionReset } from '#lib/app/session-reset.js';
import { newDraftKey } from '#lib/intake/draft.js';
import { desktopCommand } from '#lib/platform/app.js';
import { isTauri } from '#lib/platform/tauri.js';
import { sessionGuard } from '#lib/orders/write-context.js';
import { readStorage, writeStorage } from '#lib/design/storage.js';

export const versionOf = ({ id, version }: VersionedId) => ({ id, version });

export const nameOf = (p: LabelPrinter) =>
	(p.emulator ? 'Эмулятор · ' : p.system ? 'Драйвер №' + p.id + ' · ' : '') +
	p.name +
	' · ' +
	p.station;
export const printerStatus = (p: LabelPrinter) =>
	p.system && p.status === 'Готов' ? 'Очередь доступна' : p.status;
export const failure = (e: unknown) =>
	e instanceof ApiError
		? errorReason(e)
		: e instanceof Error && e.message
			? e.message
			: 'Не удалось выполнить действие. Попробуйте ещё раз';
export const active = (j: LabelJob) => ['reserved', 'queued', 'sending'].includes(j.status);
export function stage(j: LabelJob) {
	const states: Record<string, string> = {
		queued: 'В очереди',
		reserved: 'Подготовка',
		sending: 'Передача',
		blocked: 'Ожидает продолжения',
		complete: 'Печать подтверждена',
		spooled: 'Передано в очередь печати',
		unknown: j.reason || 'Результат неизвестен. Проверьте ленту',
		cancelled: 'Снято с печати'
	};
	return states[j.status] ?? 'Проверьте историю печати';
}

function ensure(current: () => boolean) {
	if (!current()) throw new Error('Сотрудник сменился. Откройте раздел заново');
}
export async function proof(id: number, purpose: LabelPurpose) {
	if (!isTauri()) throw new Error('Действие доступно на компьютере с принтером');
	const current = sessionGuard();
	const ticket = await labelChallenge({ id, purpose });
	ensure(current);
	const code = await desktopCommand<string>('thermal_prove', { id, ticket });
	ensure(current);
	return code;
}
export async function sendSnapshot(
	printer: LabelPrinter,
	token: string,
	probe: boolean,
	stillValid: () => boolean = () => true
) {
	const same = sessionGuard();
	const request_key = newDraftKey();
	const code = probe || !printer.shared ? await proof(printer.id, { kind: 'print', token }) : null;
	ensure(same);
	if (!stillValid()) throw new Error('Проверьте изменения в предпросмотре');
	return submitLabel({ token, proof: code, request_key });
}

export type Target =
	| { kind: 'system'; name: string }
	| { kind: 'usb'; id: string }
	| { kind: 'usblp'; number: number }
	| { kind: 'tcp'; ip: string; port: number }
	| { kind: 'emulator' };
export type Port = { name: string; target: Target };
export type Config = {
	model: string;
	firmware: string;
	serial: string | null;
	mode: LabelProfile['mode'] | null;
	sensor: string | null;
	width: number | null;
	q_length: number | null;
	q_gap: number | null;
	speed: number | null;
	darkness: number | null;
	stop: number | null;
	left_margin: number | null;
	vertical_offset: number | null;
};
const token = () => currentSessionToken() ?? '';
export const localQueues = () =>
	desktopCommand<{ id: number; name: string }[]>('thermal_queues', { token: token() });
export const ports = () => desktopCommand<Port[]>('thermal_ports', { token: token() });
export const pair = (printer: LabelPrinter, target: Target) =>
	desktopCommand<LabelPrinter>('thermal_bind', {
		token: token(),
		printer: versionOf(printer),
		target
	});
export async function service(printer: LabelPrinter, action: LabelService) {
	if (!isTauri()) throw new Error('Настройка доступна на компьютере с принтером');
	const same = sessionGuard();
	const ticket = await labelServiceTicket({ printer: versionOf(printer), action });
	ensure(same);
	return desktopCommand<{ printer: LabelPrinter; configuration: Config | null }>(
		'thermal_service',
		{ id: printer.id, ticket }
	);
}

export async function availablePrinters(signal?: AbortSignal) {
	const same = sessionGuard();
	const [all, local] = await Promise.all([
		labelPrinters(signal),
		isTauri() ? desktopCommand<number[]>('thermal_local') : Promise.resolve([] as number[])
	]);
	ensure(same);
	for (const id of local) {
		if (all.some((p) => p.id === id)) continue;
		try {
			const code = await proof(id, { kind: 'show' });
			ensure(same);
			if (signal?.aborted) break;
			all.push(await localLabelPrinter({ id, proof: code }));
		} catch {
			ensure(same);
		} // При отозванной привязке оставляем доступ к общим принтерам.
	}
	const available = all.filter((p) => p.shared || local.includes(p.id));
	return { all, available, local };
}

type Printers = Awaited<ReturnType<typeof availablePrinters>>;
const empty = (): Printers => ({ all: [], available: [], local: [] });
/** Выбранное устройство и подтверждённый носитель. Изменение в сети не правит открытый документ. */
export class Station {
	list = $state.raw<Printers>(empty());
	id = $state(0);
	paper = $state.raw<LabelProfile>() as LabelProfile;
	#revision = $state<number | null>(null);
	#media = new SvelteMap<string, { id: number; version: number | null; paper: LabelProfile }>();
	#controller?: AbortController;
	#key: string;
	#same = sessionGuard();
	#reset = onSessionReset(() => this.dispose());
	#timer?: ReturnType<typeof setInterval>;
	error = $state('');
	loaded = $state(false);
	constructor(catalog: LabelCatalog, key = '', chosen?: number) {
		this.paper = catalog.profiles[0]!;
		this.#key = key;
		const id = chosen ?? (key ? Number(readStorage(key)) : 0);
		if (id > 0 && Number.isSafeInteger(id)) this.id = id;
	}
	get selected() {
		return this.list.available.find((p) => p.id === this.id);
	}
	get local() {
		return this.list.local.includes(this.id);
	}
	get stale() {
		const p = this.selected;
		return !!p && (p.version !== this.#revision || !sameRoll(this.paper, p.profile));
	}
	get ready() {
		const p = this.selected;
		return !!p && p.paired && p.online && !p.paused && !p.pending && !this.stale && !this.error;
	}
	get target() {
		return this.selected && !this.stale ? versionOf(this.selected) : null;
	}
	choose(id: number, remember = true) {
		this.id = id;
		if (remember && this.#key) writeStorage(this.#key, String(id));
		this.acceptRoll();
	}
	previewRoll(p: LabelProfile) {
		this.choose(0, false);
		this.usePaper(p);
	}
	usePaper(p: LabelProfile) {
		this.paper = p;
		this.#revision = this.selected?.version ?? null;
	}
	/** Переход в соседнюю форму не изменяет размер и не принимает новую ревизию устройства. */
	rememberPaper(form: string) {
		this.#media.set(form, { id: this.id, version: this.#revision, paper: this.paper });
	}
	paperChanged(form: string, original: LabelProfile) {
		const saved = this.#media.get(form);
		return !!saved && !sameRoll(saved.paper, original);
	}
	recallPaper(form: string) {
		const saved = this.#media.get(form);
		if (!saved) return;
		this.usePaper(saved.paper);
		if (saved.id === this.id) this.#revision = saved.version;
	}
	acceptRoll() {
		const printer = this.selected;
		if (printer) this.paper = printer.profile;
		this.#revision = printer?.version ?? null;
	}
	async refresh() {
		this.#controller?.abort();
		const c = (this.#controller = new AbortController());
		try {
			const data = await availablePrinters(c.signal);
			if (c.signal.aborted || !this.#same()) return;
			this.list = data;
			if (!this.loaded && this.selected) this.acceptRoll();
			this.loaded = true;
			this.error = '';
		} catch (e) {
			if (!c.signal.aborted && this.#same()) this.error = failure(e);
		} finally {
			if (this.#controller === c) this.#controller = undefined;
		}
	}
	watch() {
		this.#timer = setInterval(() => {
			if (!this.#controller && document.visibilityState === 'visible') void this.refresh();
		}, 5000);
	}
	dispose() {
		clearInterval(this.#timer);
		this.#controller?.abort();
		this.#reset();
		this.list = empty();
	}
}
export function sameRoll(p: LabelProfile, q: LabelProfile) {
	return (Object.keys(p) as (keyof LabelProfile)[]).every((k) => p[k] === q[k]);
}
