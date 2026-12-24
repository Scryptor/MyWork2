import type { DiagnosticEntry } from '$api/DiagnosticEntry';
import { ApiError, errorReason } from '#lib/api/client.js';
import { listDiagnostics } from '#lib/api/diagnostics.js';
import { getToken } from '#lib/api/session.js';
import { watchListChanges } from '#lib/api/order-events.js';
import { app } from '#lib/app/context.svelte.js';
import { onSessionReset } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { exportDiagnosticsKit } from '#lib/platform/network.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';

export const POLL_MS = 15000;
// Исходный заказ нужен только для возврата. В общих входящих не передаём
// этот номер ни при импорте файла, ни при сверке выбранного отчёта.
type WindowState = {
	originId: number | null;
	orderId: number | null;
	reportId: number | null;
	pending: boolean;
};
let view = $state.raw<WindowState | null>(null);
let pending = $state.raw<DiagnosticEntry[]>([]);
let active = $state(false);
let total = $state(0);
let busy = $state(false);
let error = $state('');
let sync = $state(0);
type ExportKind = 'usb' | 'zip';
type ExportResult = { tone: 'success' | 'danger'; message: string };
let exporting = $state<ExportKind | null>(null);
let exportResult = $state.raw<ExportResult | null>(null);

let lifetime: AbortController | undefined;
let reading: AbortController | undefined;
let notice: string | undefined;
let notified: number | undefined;

function clearNotice() {
	if (notice) toast.dismiss(notice);
	notice = undefined;
	notified = undefined;
}

function stop() {
	lifetime?.abort();
	lifetime = undefined;
	reading?.abort();
	reading = undefined;
	clearNotice();
	view = null;
	pending = [];
	active = false;
	exporting = exportResult = null;
	sync = 0;
	total = 0;
	busy = false;
	error = '';
}
onSessionReset(stop);

export function lostAccess(e: unknown): boolean {
	if (!(e instanceof ApiError) || e.status !== 403) return false;
	// Перенос отдельно проверяет право удаления. Остальные операции требуют
	// изменения заказов. При его отзыве содержимое окон сразу убираем.
	if (e.body?.permission !== 'orders_delete') stop();
	void app.refreshMe().catch(() => {});
	return true;
}

// Во время копирования список может обновиться, свернуть инструкцию
// или перейти к сверке. Результат принадлежит сеансу, начавшему запись.
async function saveKit(kind: ExportKind) {
	if (!lifetime || exporting) return;
	const { signal } = lifetime;
	const token = getToken();
	exporting = kind;
	exportResult = null;
	let result: ExportResult;
	try {
		const unpack = kind === 'usb';
		const path = await exportDiagnosticsKit(unpack);
		if (!path) return;
		result = { tone: 'success', message: ru.pcDiagnostics.saved(path, unpack) };
	} catch (reason) {
		result = {
			tone: 'danger',
			message: reason instanceof Error ? reason.message : ru.platform.failed
		};
	} finally {
		if (!signal.aborted) exporting = null;
	}
	if (signal.aborted || token !== getToken()) return;
	if (view?.reportId === null) exportResult = result;
	else toast.show(result);
}

function announce(row: DiagnosticEntry) {
	const order = row.suggested_order_id;
	const session = lifetime;
	clearNotice();
	notified = row.receipt.id;
	notice = toast.show({
		message: order
			? `Получены данные диагностики по заказу № ${order}`
			: 'Получен отчёт диагностики ПК. Сверьте заказ.',
		duration: 12000,
		action: {
			label: 'Открыть отчёт',
			run: () => {
				if (
					!session ||
					session.signal.aborted ||
					view ||
					!pending.some((r) => r.receipt.id === row.receipt.id)
				)
					return;
				openReport(row.receipt.id, true);
			}
		}
	});
}

/** Сервер хранит не более 100 ожидающих квитанций. Получаем их без архива,
 * чтобы увидеть и новые поступления, и решения при неизменном счётчике. */
async function refresh(announceNew = true) {
	if (!active) return;
	reading?.abort();
	const request = (reading = new AbortController());
	busy = true;
	try {
		const result = await listDiagnostics({ limit: 100 }, request.signal);
		if (request.signal.aborted) return;
		const arrived = result.items.find((r) => !pending.some((p) => p.receipt.id === r.receipt.id));
		pending = result.items;
		total = result.total;
		error = '';
		sync++;
		if (notified && !pending.some((p) => p.receipt.id === notified)) clearNotice();
		if (announceNew && arrived && !view) announce(arrived);
	} catch (e) {
		if (!request.signal.aborted && !lostAccess(e)) error = errorReason(e);
	} finally {
		if (reading === request) {
			reading = undefined;
			busy = false;
		}
	}
}

export function startInbox() {
	stop();
	const session = (lifetime = new AbortController());
	const { signal } = session;
	active = true;
	const poll = () => {
		if (signal.aborted || document.visibilityState === 'hidden' || reading) return;
		void refresh();
	};
	const visibility = () => {
		if (document.visibilityState === 'hidden') {
			reading?.abort();
			reading = undefined;
			busy = false;
		} else poll();
	};
	window.addEventListener('focus', poll, { signal });
	document.addEventListener('visibilitychange', visibility, { signal });
	const timer = setInterval(poll, POLL_MS);
	const detach = watchListChanges('order', poll, 700);
	signal.addEventListener(
		'abort',
		() => {
			clearInterval(timer);
			detach();
		},
		{ once: true }
	);
	poll();
	return () => {
		if (lifetime === session) stop();
	};
}

export function openDiagnostics(orderId?: number) {
	if (!active) return;
	clearNotice();
	view = { originId: orderId ?? null, orderId: orderId ?? null, reportId: null, pending: false };
	if (!reading) void refresh(false);
}

function openReport(id: number, waiting = true) {
	if (!active) return;
	clearNotice();
	view = {
		originId: view?.originId ?? null,
		orderId: view?.orderId ?? null,
		reportId: id,
		pending: waiting
	};
}

export const inbox = {
	get exporting() {
		return exporting;
	},
	get exportResult() {
		return exportResult;
	},
	saveKit,
	clearExportResult() {
		exportResult = null;
	},
	get active() {
		return active;
	},
	get view() {
		return view;
	},
	get pending() {
		return pending;
	},
	get total() {
		return total;
	},
	get count() {
		return sync && !error ? total : undefined;
	},
	get loading() {
		return busy;
	},
	get error() {
		return error;
	},
	get sync() {
		return sync;
	},
	refresh,
	result(id: number, message: string) {
		// Решение уже подтверждено сервером. Даже если перечитать очередь
		// не удастся, этот отчёт больше не нуждается в сверке.
		if (pending.some((row) => row.receipt.id === id)) {
			pending = pending.filter((row) => row.receipt.id !== id);
			total = pending.length;
		}
		clearNotice();
		notice = toast.show({ tone: 'success', message });
	},
	openReport,
	showWorkshop(workshop: boolean) {
		if (!view?.originId || view.reportId !== null) return;
		view = { ...view, orderId: workshop ? null : view.originId };
	},
	close() {
		exportResult = null;
		view = null;
	},
	back() {
		if (view) view = { ...view, reportId: null, pending: false };
	}
};
