import type { AppSettings } from '$api/AppSettings';
import type { CurrentUser } from '$api/CurrentUser';
import type { Permission } from '$api/Permission';
import type { ServerInfo } from '$api/ServerInfo';
import type { ServicePoint } from '$api/ServicePoint';
import type { Status } from '$api/Status';
import { untrack } from 'svelte';
import { me, serverInfoWithHeaders } from '#lib/api/auth.js';
import { getSettings, listServicePoints, listStatuses } from '#lib/api/catalogs.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { labelState, enableLabels } from '#lib/api/labels.js';
import { errorReason } from '#lib/api/client.js';
import { onSessionReset } from '#lib/app/session-reset.js';
import { setCurrencySymbol } from '#lib/format/currency.svelte.js';
import { readStorage, removeStorage, writeStorage } from '#lib/design/storage.js';

/** The point chosen in the top bar, kept on this device; none stored is «Все точки». */
export const POINT_KEY = 'mw.point';

export interface AppData {
	server: ServerInfo;
	me: CurrentUser;
	statuses: Status[];
	points: ServicePoint[];
	settings: AppSettings;
}

/**
 * Statuses, points and settings as the program keeps them. The archived statuses and points come too: the
 * orders in them still show their status and point, and «В работе» still lists them. What is offered for a
 * choice leaves the archived ones out (`activePoints`, the pickers, the filters).
 */
export function readCatalogs(): Promise<[Status[], ServicePoint[], AppSettings]> {
	return Promise.all([listStatuses(true), listServicePoints(true), getSettings()]);
}

function storedPoint(points: ServicePoint[]): number | null {
	const raw = readStorage(POINT_KEY);
	const id = raw === null ? NaN : Number(raw);
	return points.some((p) => p.id === id && !p.archived) ? id : null;
}

/**
 * What every screen of the program knows: the server, the user, the catalogs and the chosen point.
 * Set by the load of `(app)/+layout.ts` before the screens render.
 */
class AppContext {
	#catalogRevision = 0;
	#statusCheck?: { revision: number; ids: Set<number> };
	#meRevision = 0;
	#labelRevision = 0;
	#enabled = $state<boolean | null>(null);
	#labelError = $state('');
	#labelScope = $state('');
	#data = $state.raw<AppData | null>(null);
	#point = $state<number | null>(null);
	#statuses = $derived(new Map((this.#data?.statuses ?? []).map((s) => [s.id, s])));

	#get(): AppData {
		if (!this.#data) throw new Error('app context is used before (app)/+layout.ts loaded it');
		return this.#data;
	}

	set(data: AppData): void {
		this.#resetLabels();
		this.#catalogRevision++;
		this.#meRevision++;
		this.#data = data;
		setCurrencySymbol(data.settings.currency_symbol);
		this.#point = storedPoint(data.points);
	}

	/** The user signed out: the next one loads their own data (`set`); the point on disk is per device. */
	reset(): void {
		this.#resetLabels();
		this.#catalogRevision++;
		this.#meRevision++;
		this.#data = null;
		this.#point = null;
		setCurrencySymbol(null);
	}

	get server(): ServerInfo {
		return this.#get().server;
	}
	get cashSupported(): boolean {
		return this.#data?.server?.cash_ledger === true;
	}
	#resetLabels() {
		this.#labelRevision++;
		this.#enabled = null;
		this.#labelScope = '';
		this.#labelError = '';
	}
	get labelsSupported() {
		return this.#data?.server?.thermal_labels === true;
	}
	get labelsEnabled() {
		return this.labelsSupported && this.#enabled === true;
	}
	get labelsLoaded() {
		return this.#enabled !== null;
	}
	get labelsError() {
		return this.#labelError;
	}
	get labelScope() {
		return this.#labelScope;
	}
	get labelUser() {
		return this.#data ? (this.#data.me.user_id ?? 0) : null;
	}
	get usesLabels() {
		return (
			this.labelsSupported &&
			(this.can('labels_print') || this.can('labels_manage') || this.can('settings_manage'))
		);
	}
	async refreshLabels(enabled?: boolean) {
		if (!this.usesLabels) {
			this.#resetLabels();
			return;
		}
		const rev = ++this.#labelRevision;
		try {
			const next = await (enabled === undefined ? labelState() : enableLabels({ enabled }));
			if (rev !== this.#labelRevision) return;
			this.#enabled = next.enabled === true;
			this.#labelScope = next.scope ?? '';
			this.#labelError = '';
		} catch (e) {
			if (rev === this.#labelRevision) this.#labelError = errorReason(e);
		}
	}
	get cashOpeningSupported(): boolean {
		return this.cashSupported && this.#data?.server?.cash_opening === true;
	}
	get legacyCashReviewSupported(): boolean {
		return this.cashSupported && this.#data?.server?.legacy_cash_review === true;
	}
	get statusVisibilitySupported(): boolean {
		return this.#data?.server?.status_visibility === true;
	}
	get firmLinkIconsSupported(): boolean {
		return this.#data?.server?.firm_link_icons === true;
	}
	get serialKindSupported(): boolean {
		return this.#data?.server?.serial_kind === true;
	}
	get warrantyRefundSupported(): boolean {
		return this.cashSupported && this.#data?.server?.warranty_refund === true;
	}
	get stockCatalogSupported(): boolean {
		return this.#data?.server?.stock_catalog === true;
	}
	get stockOperationsSupported(): boolean {
		return this.cashSupported && this.#data?.server?.stock_operations === true;
	}
	get stockEntryPurchaseSupported(): boolean {
		return (
			this.stockCatalogSupported &&
			this.stockOperationsSupported &&
			this.#data?.server?.stock_entry_purchase === true
		);
	}
	get me(): CurrentUser {
		return this.#get().me;
	}
	get statuses(): Status[] {
		return this.#get().statuses;
	}
	get points(): ServicePoint[] {
		return this.#get().points;
	}
	/** Points that can be chosen: not archived, in their order. */
	get activePoints(): ServicePoint[] {
		return this.points.filter((p) => !p.archived);
	}
	get settings(): AppSettings {
		return this.#get().settings;
	}

	get point(): number | null {
		return this.#point;
	}
	set point(id: number | null) {
		this.#point = id;
		if (id === null) removeStorage(POINT_KEY);
		else writeStorage(POINT_KEY, String(id));
	}

	/** Open mode comes with every permission from the server. */
	can(p: Permission): boolean {
		return this.me.permissions.includes(p);
	}

	statusById(id: number): Status | undefined {
		return this.#statuses.get(id);
	}

	/** При появлении новых статусов запрашиваем только их справочник, один раз на набор номеров. */
	async ensureStatuses(ids: number[]): Promise<void> {
		if (!this.#data) return;
		const missing = ids.filter((id) => !this.#statuses.has(id));
		if (!missing.length) return;
		const revision = this.#catalogRevision;
		const last = this.#statusCheck;
		if (last?.revision === revision && missing.every((id) => last.ids.has(id))) return;
		const check = { revision, ids: new Set(missing) };
		this.#statusCheck = check;
		try {
			const statuses = await listStatuses(true);
			if (this.#statusCheck === check && this.#catalogRevision === revision && this.#data)
				this.#data = { ...this.#data, statuses };
		} catch {
			// После сетевой ошибки следующая сводка сможет повторить запрос.
			if (this.#statusCheck === check) this.#statusCheck = undefined;
		}
	}

	/** Данные сотрудника и справочники обновляются независимо. */
	async refreshMe(): Promise<void> {
		const revision = ++this.#meRevision;
		const current = await me();
		if (revision === this.#meRevision && this.#data) this.#data = { ...this.#data, me: current };
	}

	/** Statuses, points and settings again, after they were changed. */
	async refreshCatalogs({ syncClock = false }: { syncClock?: boolean } = {}): Promise<void> {
		// Только последнее чтение текущего сеанса может менять справочники и часы.
		const revision = ++this.#catalogRevision;
		const initialStatuses = untrack(() => this.#data?.statuses);
		const [statuses, points, settings] = await readCatalogs();
		if (revision !== this.#catalogRevision) return;
		if (syncClock || settings.timezone !== this.#get().settings.timezone) {
			// Обновляем часы и зону одновременно, как при входе в программу.
			const { data, headers } = await serverInfoWithHeaders();
			if (revision !== this.#catalogRevision) return;
			serverClock.sync(data.server_time, settings.timezone, Date.now(), headers.get('Date'));
		}
		// Пока загружались остальные справочники, сводка могла обновить статусы отдельно.
		const current = this.#get();
		this.#data = {
			...current,
			statuses: current.statuses === initialStatuses ? statuses : current.statuses,
			points,
			settings
		};
		setCurrencySymbol(settings.currency_symbol);
		if (this.#point !== null && !points.some((p) => p.id === this.#point && !p.archived)) {
			this.point = null;
		}
	}
}

export const app = new AppContext();

onSessionReset(() => app.reset());
