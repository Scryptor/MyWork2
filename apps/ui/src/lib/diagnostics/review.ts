import type { DiagnosticDecision } from '$api/DiagnosticDecision';
import type { DiagnosticReceipt } from '$api/DiagnosticReceipt';
import type { DiagnosticTarget } from '$api/DiagnosticTarget';
import type { DiagnosticWarning } from '$api/DiagnosticWarning';

export const warnings: Record<DiagnosticWarning, string> = {
	different_order: 'Предложение отправителя или номер в файле не совпадает с выбранным заказом.',
	ambiguous_barcode: 'Этот штрихкод встречается в нескольких заказах.',
	model_mismatch: 'Модель устройства отличается от модели в заказе.',
	serial_mismatch: 'Серийный номер не совпадает с номером в заказе.',
	older_revision: 'У этого осмотра есть более новая редакция.',
	other_revision_order: 'Другая редакция этого осмотра принята в другой заказ.'
};

/** Здесь только явный номер от сотрудника. Номер из штрихкода определяет сервер. */
export function orderNumber(value: string) {
	const text = value.trim();
	if (!/^\d+$/.test(text)) return null;
	const id = Number(text);
	return Number.isSafeInteger(id) && id > 0 ? id : null;
}

export function sourceChanged(shown: DiagnosticTarget, fresh: DiagnosticTarget) {
	const from = shown.current_order;
	const now = fresh.current_order;
	return (
		shown.receipt.version !== fresh.receipt.version ||
		shown.receipt.state !== fresh.receipt.state ||
		from?.id !== now?.id ||
		from?.version !== now?.version ||
		from?.serial !== now?.serial ||
		from?.device_type !== now?.device_type ||
		from?.brand !== now?.brand ||
		from?.model !== now?.model
	);
}

export function assignment(
	receipt: DiagnosticReceipt,
	target: DiagnosticTarget | null,
	confirmed: boolean,
	description: string,
	move: boolean
): DiagnosticDecision | null {
	if (
		!target?.selected ||
		target.receipt.id !== receipt.id ||
		target.receipt.version !== receipt.version ||
		target.receipt.state !== receipt.state ||
		target.receipt.order_id !== receipt.order_id ||
		(!confirmed && target.warnings.length)
	)
		return null;
	const text = description.trim();
	if (
		Array.from(text).length > 500 ||
		Array.from(text).some((c) => c !== '\n' && /\p{Cc}/u.test(c))
	)
		return null;
	const fields = {
		version: receipt.version,
		order_id: target.selected.id,
		order_version: target.selected.version,
		reviewed: target.warnings
	};
	if (!move)
		return receipt.state === 'pending' && receipt.order_id === null
			? { kind: 'accept', ...fields, note: text }
			: null;
	const from = target.current_order;
	if (
		receipt.state !== 'accepted' ||
		!text ||
		!from ||
		from.id !== receipt.order_id ||
		from.id === target.selected.id
	)
		return null;
	return {
		kind: 'move',
		...fields,
		from_order_id: from.id,
		from_order_version: from.version,
		reason: text
	};
}

export function fileProblem(file: Pick<File, 'name' | 'size'>): string | null {
	if (!file.name.toLowerCase().endsWith('.mwdiag'))
		return 'Выберите файл отчёта с расширением .mwdiag.';
	if (!file.size) return 'Файл пуст. Выберите сохранённый отчёт.';
	if (file.size > 64 * 1024 * 1024) return 'Размер отчёта превышает 64 МиБ.';
	return null;
}
