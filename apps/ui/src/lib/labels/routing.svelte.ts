import type { LabelPrinter } from '$api/LabelPrinter';
import type { LabelSource } from '$api/LabelSource';
import type { DocumentKind } from '$api/DocumentKind';
import type { DocumentTarget } from '#lib/api/documents.js';
import { previewLabel } from '#lib/api/labels.js';
import { app } from '#lib/app/context.svelte.js';
import { readStorage, removeStorage, writeStorage } from '#lib/design/storage.js';
import { sessionGuard } from '#lib/orders/write-context.js';
import { isTauri } from '#lib/platform/tauri.js';

export interface LabelAccount {
	scope: string;
	user: number;
}
export interface ThermalPlan extends LabelAccount {
	id: number;
	version: number;
	automatic: boolean;
	copies?: number;
}
export interface ThermalJob {
	source: LabelSource;
	plan: ThermalPlan | null;
}
const key = ({ scope, user }: LabelAccount) => 'mw.labels.documents.' + scope + '.' + user;
const lastKey = (user: number) => 'mw.labels.selected.' + user;
let revision = $state(0);
if (typeof window !== 'undefined')
	window.addEventListener('storage', (e) => {
		if (!e.key || e.key.startsWith('mw.labels.')) revision++;
	});

export const readyForAutomatic = (p: LabelPrinter) =>
	p.paired && p.online && !p.pending && !p.paused;

export function rememberRoute(
	account: LabelAccount,
	printer: LabelPrinter | null,
	automatic: boolean
) {
	if (printer && account.scope) {
		writeStorage(
			key(account),
			JSON.stringify({
				id: printer.id,
				version: printer.version,
				automatic: automatic && isTauri() && readyForAutomatic(printer)
			})
		);
		writeStorage(lastKey(account.user), account.scope);
	} else {
		removeStorage(key(account));
		removeStorage(lastKey(account.user));
	}
	revision++;
}
export function routeFor(account: LabelAccount): ThermalPlan | null {
	void revision;
	if (!account.scope) return null;
	try {
		const data = JSON.parse(readStorage(key(account)) ?? 'null');
		if (
			!Number.isSafeInteger(data?.id) ||
			data.id <= 0 ||
			!Number.isSafeInteger(data.version) ||
			data.version <= 0
		)
			return null;
		return {
			...account,
			id: data.id,
			version: data.version,
			automatic: isTauri() && data.automatic === true
		};
	} catch {
		return null;
	}
}
export function autoPrintFor(account: LabelAccount) {
	return routeFor(account)?.automatic === true;
}
/** При старом сервере или отзыве права не отправляем наклейку системному принтеру по умолчанию. */
export function accountForLabels(): LabelAccount | null {
	void revision;
	const user = app.labelUser;
	if (user === null || user === undefined) return null;
	const scope = app.labelScope || readStorage(lastKey(user));
	return scope ? { scope, user } : null;
}
export function preferredThermal() {
	const account = accountForLabels();
	return account ? routeFor(account) : null;
}
export function canUseThermal() {
	return app.labelsEnabled && app.can('labels_print');
}
export function documentSource(
	kind: DocumentKind,
	t: DocumentTarget,
	pages = ''
): LabelSource | null {
	if (kind === 'sticker' && t.orderId !== undefined)
		return { kind: 'orders', order_ids: [t.orderId], pages, portrait: false };
	if (kind === 'cell_sticker' && t.rackId !== undefined)
		return {
			kind: 'cells',
			rack_id: t.rackId,
			shelf: t.shelf ?? null,
			cell: t.cell ?? null,
			pages,
			portrait: false
		};
	return null;
}
export function stockSource(item_id: number): LabelSource {
	return { kind: 'stock', item_id, price: null, place: null, portrait: false };
}
export async function automaticSticker(plan: ThermalPlan, id: number, copies: number) {
	const same = sessionGuard();
	if (!plan.automatic || !isTauri()) throw new Error('Автопечать этикеток не включена');
	const { availablePrinters, sendSnapshot, versionOf } = await import('./printers.svelte.js');
	if (!same()) throw new Error('Сотрудник сменился');
	const { available } = await availablePrinters();
	const printer = available.find((p) => p.id === plan.id);
	if (!printer || !readyForAutomatic(printer))
		throw new Error(printer?.status || 'Выбранный термопринтер недоступен');
	if (printer.version !== plan.version)
		throw new Error('Принтер или рулон изменился. Подтвердите автопечать заново.');
	if (!same()) throw new Error('Сотрудник сменился');
	const source = documentSource('sticker', { orderId: id })!;
	const page = await previewLabel({
		source,
		printer: versionOf(printer),
		profile: printer.profile,
		copies
	});
	if (!same()) throw new Error('Сотрудник сменился');
	if (page.blockers.length || page.warnings.length)
		throw new Error(page.blockers[0] ?? page.warnings[0]);
	return sendSnapshot(printer, page.token, false, same);
}
