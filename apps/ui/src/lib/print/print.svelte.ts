import { beginFailure } from '#lib/support/journal.js';
// Printing a document (plan 6): the desktop program prints on the printer of its kind (acts, labels) of
// this computer; a browser, or a computer without a printer, shows the preview — the pages and «Сохранить
// PDF». A failure is a notice with «Предпросмотр»: printing never throws at whoever asked for it (an
// intake, an issue: their order is saved already).

import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
import { goto } from '$app/navigation';
import { resolve } from '$app/paths';
import type { DocumentKind } from '$api/DocumentKind';
import type { DocumentPages } from '$api/DocumentPages';
import { ApiError, errorMessage } from '#lib/api/client.js';
import {
	documentBatchPdf,
	documentPages,
	documentPdf,
	type DocumentPdf,
	type DocumentTarget,
	type PdfOptions
} from '#lib/api/documents.js';
import { onSessionReset } from '#lib/app/session-reset.js';
import { registerHotkey } from '#lib/design/hotkeys.svelte.js';
import { layers } from '#lib/design/layers.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import { sessionGuard } from '#lib/orders/write-context.js';
import { app } from '#lib/app/context.svelte.js';
import {
	automaticSticker,
	canUseThermal,
	documentSource,
	preferredThermal,
	stockSource,
	type ThermalJob,
	type ThermalPlan
} from '#lib/labels/routing.svelte.js';
import { downloadBlob } from '#lib/platform/download.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import {
	canPrintDirectly,
	listPrinters,
	printFormat,
	printerDpi as deviceDpi,
	printPages,
	printPdf,
	type PrintFormat
} from './platform.js';
import { printSettings, type PrintSettings } from './settings.svelte.js';

/** The pages of the preview: enough for a screen. */
export const PREVIEW_DPI = 110;

/** Сетка штрихкода акта в PDF и предпросмотре. Запасное разрешение для больших листов и старой программы. */
export const ACT_DPI = 300;

/** Пока формат неизвестен, подсказка не обещает конкретного разрешения или PDF. */
export const actDpiHelp = (format: PrintFormat | null, inProgram = false): string => {
	if (format === 'png') return ru.help.print.dpiActsPng;
	if (format === null && inProgram) return ru.help.print.dpiActsNeutral;
	return ru.help.print.dpiActsPdf;
};

/** Printed on the label printer in the label's size; the rest are acts on A4. */
export const isLabel = (kind: DocumentKind): boolean =>
	kind === 'sticker' || kind === 'calibration' || kind === 'cell_sticker';

/** Of an order: everything but the blank act and the calibration label (`DocumentKind::for_order`). */
export const forOrder = (kind: DocumentKind): boolean =>
	kind !== 'blank_intake_act' && kind !== 'calibration' && kind !== 'cell_sticker';

export const documentName = (kind: DocumentKind): string => ru.print.documents[kind];

export const checklistTitle = (stage: 'intake' | 'outgoing') =>
	stage === 'intake' ? 'Чек-лист при приёме' : 'Чек-лист при выдаче';
/** The title of a document: of the order, a sample of a document of an order, or the document itself. */
export function documentTitle(kind: DocumentKind, target: DocumentTarget): string {
	const name = target.checklist ? checklistTitle(target.checklist) : documentName(kind);
	if (kind === 'cell_sticker' && target.rackId !== undefined)
		return target.shelf !== undefined && target.cell !== undefined
			? ru.print.cellSticker(target.code ?? '')
			: ru.print.rackStickers(target.code ?? '');
	if (target.orderId !== undefined) return ru.print.ofOrder(name, target.orderId);
	return forOrder(kind) ? ru.print.sample(name) : name;
}

/** The printer of a document, its copies and, for a label, the size of the paper. */
export function printTarget(kind: DocumentKind): {
	printer: string | null;
	copies: number;
	mediaMm: [number, number] | null;
} {
	return isLabel(kind)
		? {
				printer: printSettings.labelPrinter,
				// The copies are of the order's labels; a sticker of a cell is printed once.
				copies: kind === 'cell_sticker' ? 1 : printSettings.labelCopies,
				mediaMm: printSettings.labelMm
			}
		: { printer: printSettings.actPrinter, copies: printSettings.actCopies, mediaMm: null };
}

/** Разрешение до опроса принтера актов. У наклеек его всегда задаёт пользователь. */
export const printerDpi = (kind: DocumentKind): number =>
	isLabel(kind) ? printSettings.dpi : ACT_DPI;

/**
 * How the server makes it: the barcode fitted to the printer's dots (a preview too, so it shows what is
 * printed); a label in its size, moved by its offset. Acts on A4 get neither.
 */
export function documentOptions(kind: DocumentKind): PdfOptions {
	return isLabel(kind)
		? {
				printerDpi: printerDpi(kind),
				labelMm: printSettings.labelMm,
				offsetMm: printSettings.offsetMm
			}
		: { printerDpi: printerDpi(kind) };
}

/** Вид акта зависит от признака статуса перед выдачей. Переименование его не меняет. */
export const issueKind = (warrantyIntake: boolean | undefined): DocumentKind =>
	warrantyIntake ? 'warranty_issue_act' : 'issue_act';

/**
 * Ctrl/⌘P: an order not issued yet prints its intake act, an issued one its issue act. An order issued
 * again after a warranty case gets the ordinary one too: the order itself does not record a past warranty
 * case (only its history does), so the act after warranty is in «Печать ▾».
 */
export const shortcutKind = (issued: boolean): DocumentKind =>
	issued ? 'issue_act' : 'intake_act';

export const isIssueAct = (kind: DocumentKind) =>
	kind === 'issue_act' || kind === 'warranty_issue_act';

/** «Печать ▾» of an order: the acts and the sticker; the warranty acts once it has been issued. */
export function menuDocuments(wasIssued: boolean, boughtOut = false): DocumentKind[] {
	const kinds: DocumentKind[] = [
		'intake_act',
		'issue_act',
		'sticker',
		...(wasIssued ? (['warranty_intake_act', 'warranty_issue_act'] as const) : [])
	];
	return boughtOut ? kinds.filter((kind) => !isIssueAct(kind)) : kinds;
}

/** The documents of an order a batch can be made of (the menu of the selection bar). */
export const BATCH_DOCUMENTS: readonly DocumentKind[] = [
	'intake_act',
	'issue_act',
	'warranty_intake_act',
	'warranty_issue_act',
	'sticker'
];

/** A document for the preview, and the others of the same order it can switch to. */
export interface PreviewRequest {
	thermal?: ThermalJob;
	standard?: boolean;
	copies?: number;
	kind: DocumentKind;
	target: DocumentTarget;
	kinds: readonly DocumentKind[];
}

/**
 * What a document is of, as a key: `o<order>`, `r<rack>.<shelf>.<cell>` for a cell, `r<rack>` for a whole
 * rack, empty for a document of nothing (the blank act, a sample). The queue of the preview and the jobs
 * being sent tell their documents apart by it.
 */
export function targetKey(t: DocumentTarget): string {
	if (t.checklist) return 'o' + t.orderId + ':checklist:' + t.checklist;
	if (t.orderId !== undefined)
		return t.intakeCopies ? `o${t.orderId}:intake${t.intakeCopies}` : `o${t.orderId}`;
	if (t.rackId === undefined) return '';
	return t.shelf !== undefined && t.cell !== undefined
		? `r${t.rackId}.${t.shelf}.${t.cell}`
		: `r${t.rackId}`;
}

const sameRequest = (a: PreviewRequest, b: PreviewRequest) =>
	a.kind === b.kind &&
	targetKey(a.target) === targetKey(b.target) &&
	JSON.stringify(a.thermal?.source) === JSON.stringify(b.thermal?.source);

/**
 * The preview of the program's frame: one at a time; the documents asked meanwhile (the sticker after the
 * act of an intake) wait and come one after another.
 */
class Preview {
	#queue = $state.raw<PreviewRequest[]>([]);

	get current(): PreviewRequest | null {
		return this.#queue[0] ?? null;
	}

	open(request: PreviewRequest): void {
		if (this.#queue.some((r) => sameRequest(r, request))) return;
		this.#queue = [...this.#queue, request];
	}

	/** The one shown goes; the next one waiting comes. */
	close(): void {
		this.#queue = this.#queue.slice(1);
	}

	thermal(kind: DocumentKind, target: DocumentTarget, plan: ThermalPlan, pages: string) {
		const first = this.current;
		const source = documentSource(kind, target, pages);
		if (first && source)
			this.#queue = [
				{ kind, target, kinds: first.kinds, thermal: { source, plan } },
				...this.#queue.slice(1)
			];
	}
	standard(): void {
		const first = this.current;
		if (first?.thermal)
			this.#queue = [{ ...first, thermal: undefined, standard: true }, ...this.#queue.slice(1)];
	}

	reset(): void {
		this.#queue = [];
	}
}

export const preview = new Preview();

export function openStockLabel(itemId: number) {
	if (canUseThermal() && app.can('stock_view'))
		preview.open({
			kind: 'sticker',
			target: {},
			kinds: ['sticker'],
			thermal: { source: stockSource(itemId), plan: preferredThermal() }
		});
}

onSessionReset(() => {
	preview.reset();
	sending.clear();
	stopBatch();
	batch.stopper = null;
	batch.progress = null;
});

/** The preview of a document; `kinds` — the documents of the same order it can switch to. */
export function openPreview(
	kind: DocumentKind,
	target: DocumentTarget,
	kinds: readonly DocumentKind[] = [kind],
	copies?: number,
	standard = false
): void {
	// После отказа в печати устаревшей версии открываем актуальный документ.
	if (target.checklistVersion !== undefined) {
		target = { ...target };
		delete target.checklistVersion;
	}
	const plan = standard ? null : preferredThermal();
	const source = plan ? documentSource(kind, target) : null;
	preview.open({
		kind,
		target,
		...(source ? { thermal: { source, plan } } : {}),
		...(standard ? { standard: true } : {}),
		...(copies === undefined ? {} : { copies }),
		kinds: kinds.includes(kind) ? kinds : [kind, ...kinds]
	});
}

/** The pages of the preview, the barcode as it is printed. */
export function previewPages(
	kind: DocumentKind,
	target: DocumentTarget,
	signal?: AbortSignal,
	pages?: string
): Promise<DocumentPages> {
	return documentPages(
		kind,
		target,
		withPages({ ...documentOptions(kind), dpi: PREVIEW_DPI }, pages),
		signal
	);
}

/** The options of a document with the pages chosen in the preview; none chosen — the whole document. */
const withPages = <T extends object>(opts: T, pages: string | undefined): T =>
	pages === undefined ? opts : { ...opts, pages };

/**
 * При 401 останавливаем весь комплект, даже если интерфейс ещё не завершил сеанс.
 * В том числе не отправляем наклейку после отказа в печати акта.
 */
function printSessionExpired() {
	const active = sessionGuard();
	let unauthorized = false;
	return (error?: unknown) => {
		if (error instanceof ApiError && error.code === 'unauthenticated') unauthorized = true;
		return unauthorized || !active();
	};
}

async function downloadPdf(load: () => Promise<DocumentPdf>, warning: (count: number) => string) {
	const expired = printSessionExpired();
	try {
		const { blob, filename, splitActs = 0 } = await load();
		if (expired()) return;
		downloadBlob(filename, blob);
		if (splitActs > 0 && !expired()) toast.show({ message: warning(splitActs) });
	} catch (error) {
		if (!expired(error)) throw error;
	}
}

/**
 * «Сохранить PDF»: the file under the name the server gave it; the desktop program keeps it in Downloads.
 * `pages`: only those («1,3-4», from the preview).
 */
export function savePdf(kind: DocumentKind, target: DocumentTarget, pages?: string): Promise<void> {
	return downloadPdf(
		() => documentPdf(kind, target, withPages(documentOptions(kind), pages)),
		() => ru.print.splitAct
	);
}

/** «Сохранить PDF» of several orders: one file, a document of each; a failure (no such order) throws. */
export function savePdfBatch(kind: DocumentKind, orderIds: number[]): Promise<void> {
	return downloadPdf(
		() => documentBatchPdf(kind, orderIds, documentOptions(kind)),
		ru.print.splitBatch
	);
}

/** Bytes in base64, a piece at a time: `String.fromCharCode` takes only so many arguments. */
async function base64Of(blob: Blob): Promise<string> {
	const bytes = new Uint8Array(await blob.arrayBuffer());
	const CHUNK = 0x8000;
	let binary = '';
	for (let i = 0; i < bytes.length; i += CHUNK)
		binary += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
	return btoa(binary);
}

/** No printer to print on: none in the system (`found` false), or none chosen and no default one. */
class NoPrinter extends Error {
	constructor(readonly found: boolean) {
		super();
	}
}

async function printerName(chosen: string | null): Promise<string> {
	const failed = beginFailure('Печать · ' + (chosen ?? 'принтер по умолчанию'));
	const printers = await listPrinters();
	if (printers.length === 0) {
		failed(ru.print.noPrintersFound);
		throw new NoPrinter(false);
	}
	const name = chosen ?? printers.find((p) => p.is_default)?.name;
	if (name === undefined) {
		failed(ru.print.noPrinterChosen);
		throw new NoPrinter(true);
	}
	return name;
}

/**
 * The document to the printer in the format of this system: a PDF to CUPS, pages of PNG to Windows. The
 * server picks the pages of `selection` for both, so the commands of the program print what they get.
 */
async function send(
	kind: DocumentKind,
	target: DocumentTarget,
	printer: string,
	settings: PrintOptions & { expired: () => boolean; actColor: PrintSettings['actColor'] }
): Promise<number> {
	let copies = settings.copies ?? printTarget(kind).copies;
	const { expired, actColor } = settings;
	const label = isLabel(kind);
	const color = label || actColor === 'driver' ? {} : { color: actColor };
	// Экземпляры уже сформированы сервером, даже когда они занимают несколько листов.
	if (kind === 'intake_act' && target.intakeCopies) copies = 1;
	const { mediaMm } = printTarget(kind);
	const opts = withPages(documentOptions(kind), settings.pages);
	const format = await printFormat();
	if (expired()) return 0;
	if (format === 'png') {
		const dpi = label ? printerDpi(kind) : await deviceDpi(printer).catch(() => ACT_DPI);
		if (expired()) return 0;
		const render = (resolution: number) =>
			documentPages(kind, target, { ...opts, dpi: resolution, printerDpi: resolution });
		// Большой акт (например, A3 при 600 dpi) может превысить предел растра.
		// Повторяем только построение страниц, пока принтер не получал задание.
		const pages = await render(dpi).catch((error: unknown) => {
			if (
				!expired() &&
				!label &&
				dpi > ACT_DPI &&
				error instanceof ApiError &&
				error.code === 'validation' &&
				error.body?.fields.some((f) => f.field === 'dpi' && f.code === 'too_many_pixels')
			)
				return render(ACT_DPI);
			throw error;
		});
		if (expired()) return 0;
		await printPages({
			...color,
			printer,
			pagesBase64: pages.pages,
			dpi: pages.dpi,
			widthMm: pages.width_mm,
			heightMm: pages.height_mm,
			label,
			copies
		});
		return pages.split_acts ?? 0;
	}
	const { blob, splitActs = 0 } = await documentPdf(kind, target, opts);
	if (expired()) return 0;
	const pdfBase64 = await base64Of(blob);
	if (expired()) return 0;
	await printPdf({ printer, pdfBase64, copies, mediaMm, ...color });
	return splitActs;
}

/** Why there is no printer: none in the system, or none chosen and no default one. */
const noPrinterText = (e: NoPrinter) =>
	!e.found ? ru.print.noPrintersFound : ru.print.noPrinterChosen;

/** The notice of a document asked over a form: no printer, and the way to «Настройки → Печать». */
const showNoPrinter = (message: string, expired: () => boolean) =>
	toast.show({
		message,
		tone: 'danger',
		action: {
			label: ru.print.printSettings,
			run: () => {
				if (!expired()) return goto(resolve('settings/print'));
			}
		}
	});

function failureReason(e: unknown): string {
	return e instanceof ApiError ? errorMessage(e) : e instanceof Error ? e.message.trim() : '';
}

function failureText(e: unknown): string {
	const text = failureReason(e);
	return text ? ru.print.failedWith(text) : ru.print.failed;
}

/**
 * The documents on their way to a printer (`kind:targetKey:pages`). Each press of Ctrl/⌘P or of the menu is
 * a job, and nothing shows until the printer has it: a second press then is dropped, not a second sheet.
 * Other pages of the same document (chosen in the preview) are another job.
 */
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping, nothing renders it
const sending = new Map<string, () => boolean>();

export interface PrintOptions {
	/** Выбор при подтверждении приёма. null сохраняет системную печать даже после смены настроек. */
	thermal?: ThermalPlan | null;
	/** Количество копий для одного задания принтеру. */
	copies?: number;
	/**
	 * The preview does not open by itself: asked from the preview (its «Печать»), or over a form that stays
	 * open (the intake with another order typed). Without a printer a notice says why and leads to
	 * «Настройки → Печать». A browser has no printer: the caller does not ask then.
	 */
	noPreview?: boolean;
	/** Only these pages («1,3-4»), chosen in the preview; none — every page. */
	pages?: string;
}

/**
 * Prints a document on this computer and says where it went. In a browser, or without a printer, the
 * preview opens instead (with `noPreview` and no printer: a notice); a failure is a notice with its text
 * and «Предпросмотр». The same pages of the same document of the same order asked again while they are
 * being sent are dropped. Never throws.
 */
export async function printDocument(
	kind: DocumentKind,
	target: DocumentTarget,
	opts: PrintOptions = {}
): Promise<void> {
	const expired = printSessionExpired();
	const noPrinterNotice = await printOne(kind, target, opts, expired);
	if (noPrinterNotice !== null && !expired()) showNoPrinter(noPrinterNotice, expired);
}

/** `printDocument` without the notice about a missing printer: its text is returned for the caller to show. */
async function printOne(
	kind: DocumentKind,
	target: DocumentTarget,
	opts: PrintOptions,
	expired: (error?: unknown) => boolean
): Promise<string | null> {
	if (expired()) return null;
	const plan = opts.thermal === undefined ? preferredThermal() : opts.thermal;
	const source = plan ? documentSource(kind, target, opts.pages) : null;
	if (plan && source) {
		const copies = plan.copies ?? opts.copies ?? printTarget(kind).copies;
		if (opts.thermal?.automatic && kind === 'sticker' && target.orderId !== undefined) {
			const key = 'thermal:' + target.orderId;
			if (sending.has(key)) return null;
			sending.set(key, expired);
			try {
				if (!canUseThermal() || app.labelScope !== plan.scope || app.labelUser !== plan.user)
					throw new Error('Нет доступа к выбранному термопринтеру');
				const receipt = await automaticSticker(plan, target.orderId, copies);
				if (!expired())
					toast.show({
						message:
							'Наклейка заказа №' +
							target.orderId +
							' · задание №' +
							receipt.id +
							' принято. Результат в истории этикеток.'
					});
			} catch (e) {
				if (!expired(e))
					toast.show({ message: failureText(e) + ' Проверьте историю этикеток.', tone: 'danger' });
			} finally {
				if (sending.get(key) === expired) sending.delete(key);
			}
		} else if (opts.thermal && opts.noPreview) {
			toast.show({ message: 'Откройте заказ для подтверждения печати наклейки.' });
		} else {
			preview.open({ kind, target, copies, kinds: [kind], thermal: { plan, source } });
		}
		return null;
	}
	if (!canPrintDirectly()) {
		openPreview(kind, target, [kind], opts.copies, opts.thermal === null);
		return null;
	}
	const job = `${kind}:${targetKey(target)}:${opts.pages ?? ''}`;
	if (sending.has(job)) return null;
	sending.set(job, expired);
	try {
		const { actColor } = printSettings;
		const printer = await printerName(printTarget(kind).printer);
		if (expired()) return null;
		const splitActs = await send(kind, target, printer, { ...opts, expired, actColor });
		if (expired()) return null;
		const sent = ru.print.sent(printer);
		toast.show({
			message: splitActs > 0 ? `${sent}. ${ru.print.splitAct}` : sent,
			tone: 'success'
		});
	} catch (e) {
		if (expired(e)) return null;
		if (e instanceof NoPrinter) {
			if (opts.noPreview) return noPrinterText(e);
			openPreview(kind, target, [kind], opts.copies, opts.thermal === null);
			return null;
		}
		toast.show({
			message: failureText(e),
			tone: 'danger',
			action: {
				label: ru.print.preview,
				run: () => {
					if (!expired()) openPreview(kind, target, [kind], opts.copies, opts.thermal === null);
				}
			}
		});
	} finally {
		// В новом сеансе уже могли отправить документ с таким же номером.
		if (sending.get(job) === expired) sending.delete(job);
	}
	return null;
}

/**
 * Several documents of one order (the act and the sticker of an intake), one after another. Without a
 * printer over a form that stays open the notice is one: the same words are not told twice.
 */
export async function printDocuments(
	kinds: readonly DocumentKind[],
	target: DocumentTarget,
	opts: PrintOptions = {}
): Promise<void> {
	const expired = printSessionExpired();
	const notices: string[] = [];
	for (const kind of kinds) {
		const document =
			kind !== 'intake_act' && target.intakeCopies ? { orderId: target.orderId } : target;
		const notice = await printOne(kind, document, opts, expired);
		if (expired()) return;
		if (notice !== null && !notices.includes(notice)) notices.push(notice);
	}
	for (const notice of notices) showNoPrinter(notice, expired);
}

/**
 * Ctrl/⌘P of an open order (the panel, the full card): `run` prints its act. Works in fields; over a
 * dialog or a menu the key does nothing, nor do the repeats of a held key. Either way it is taken: the
 * browser's printing of the page never opens there. While `when` says false the key goes to an older
 * registration (the card under the panel).
 */
export function printShortcut(run: () => void, when: () => boolean = () => true): () => void {
	return registerHotkey(
		workspaceKeys.value.printAct,
		(e) => {
			if (!e.repeat && !layers.blocking) run();
		},
		{ allowInFields: true, allowWithOverlay: true, when }
	);
}

/** The most orders of one batch: the server takes no more (`order_ids/too_many`). */
export const BULK_PRINT_LIMIT = 100;

/** How many numbers of the failed a notice names; the rest are «и ещё N». */
const FAILED_SHOWN = 5;

/**
 * What a batch came to. `printer` is null when nothing was sent: no printer, or another batch was running
 * (that call is dropped and tells nothing).
 */
export interface BatchPrintResult {
	sent: number;
	splitActs: number;
	failed: { number: string; text: string }[];
	stopped: boolean;
	printer: string | null;
}

/**
 * The batch being printed: how far it is, kept here (not in the list of orders) so the list shows it again
 * and can stop it after the user has left it and come back. Null while none runs.
 */
class RunningBatch {
	progress = $state.raw<{ done: number; total: number } | null>(null);
	stopper: AbortController | null = null;
}

export const batch = new RunningBatch();

/** Stops the batch running after the order being sent; nothing when none runs. */
export function stopBatch(): void {
	batch.stopper?.abort();
}

/**
 * The documents of several orders to the printer of their kind, one order after another (`send`). The
 * printer is chosen once; a failure of one order is noted and the rest go on. `signal` stops it after the
 * order being sent, never in the middle of one. One batch at a time: a second call is dropped (nothing
 * sent). Without a printer one notice says so. Never throws. `number` is how the order is named in a notice.
 */
export async function printBatch(
	kind: DocumentKind,
	orders: { id: number; number: string }[],
	opts: { onprogress?: (done: number, total: number) => void; signal?: AbortSignal } = {}
): Promise<BatchPrintResult> {
	const result: BatchPrintResult = {
		sent: 0,
		splitActs: 0,
		failed: [],
		stopped: false,
		printer: null
	};
	if (batch.stopper) return result;
	const plan = preferredThermal();
	if (kind === 'sticker' && plan && orders.length && !opts.signal?.aborted) {
		preview.open({
			kind,
			target: orders.length === 1 ? { orderId: orders[0]!.id } : {},
			kinds: [kind],
			copies: printTarget(kind).copies,
			thermal: {
				plan,
				source: { kind: 'orders', order_ids: orders.map((o) => o.id), pages: '', portrait: false }
			}
		});
		return result;
	}
	const expired = printSessionExpired();
	const ended: BatchPrintResult = {
		sent: 0,
		splitActs: 0,
		failed: [],
		stopped: true,
		printer: null
	};
	if (expired()) return ended;
	const stopper = new AbortController();
	const stopped = () => stopper.signal.aborted || opts.signal?.aborted === true;
	batch.stopper = stopper;
	batch.progress = { done: 0, total: orders.length };
	try {
		const { actColor } = printSettings;
		let printer: string;
		try {
			printer = await printerName(printTarget(kind).printer);
		} catch (e) {
			if (expired(e)) return ended;
			if (e instanceof NoPrinter) showNoPrinter(noPrinterText(e), expired);
			else toast.show({ message: failureText(e), tone: 'danger' });
			return result;
		}
		if (expired()) return ended;
		result.printer = printer;
		for (const [i, order] of orders.entries()) {
			try {
				const splitActs = await send(kind, { orderId: order.id }, printer, { expired, actColor });
				if (expired()) return ended;
				result.sent++;
				result.splitActs += splitActs;
			} catch (e) {
				if (expired(e)) return ended;
				result.failed.push({ number: order.number, text: failureReason(e) });
			}
			batch.progress = { done: i + 1, total: orders.length };
			try {
				opts.onprogress?.(i + 1, orders.length);
			} catch {
				// A broken screen does not stop the sheets.
			}
			if (expired()) return ended;
			if (stopped() && i + 1 < orders.length) {
				result.stopped = true;
				break;
			}
		}
		return result;
	} finally {
		if (batch.stopper === stopper) {
			batch.progress = null;
			batch.stopper = null;
		}
	}
}

/**
 * The notices of a finished batch: where it went and how many, after failures and «Остановить» too (the
 * user knows what is in the printer's tray), and the numbers of those that did not print.
 */
export function showBatchResult(r: BatchPrintResult): void {
	if (r.printer !== null && r.sent > 0) {
		const sent = ru.print.batchSent(r.printer, r.sent);
		toast.show({
			message: r.splitActs > 0 ? `${sent}. ${ru.print.splitBatch(r.splitActs)}` : sent,
			tone: 'success'
		});
	}
	if (r.failed.length > 0) {
		const shown = r.failed.slice(0, FAILED_SHOWN).map((f) => f.number);
		const first = r.failed[0]!;
		const reason =
			!first.text || r.failed.every((f) => f.text === first.text)
				? first.text
				: first.number + ': ' + first.text;
		toast.show({
			message: ru.print.batchFailed(shown, r.failed.length - shown.length, reason),
			tone: 'danger'
		});
	}
}
