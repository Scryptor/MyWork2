import type { DiagnosticReceipt } from '$api/DiagnosticReceipt';
import type { DiagnosticOrder } from '$api/DiagnosticOrder';
import { formatPrecise } from '#lib/format/date.js';
import { ru } from '#lib/i18n/ru.js';

const t = ru.pcDiagnostics;
export const destination = (target: DiagnosticOrder | null) =>
	!target ? t.noOrder : target.kind === 'number' ? t.order(target.id) : t.barcode(target.value);

export function reportTitle(r: DiagnosticReceipt) {
	const s = r.summary;
	return [
		s ? t.stages[s.stage] : null,
		formatPrecise(s?.captured_at ?? r.received_at),
		t.revision(r.revision),
		'№ ' + r.id
	]
		.filter(Boolean)
		.join(' · ');
}

export const serialLabel = (serial?: string | null) =>
	serial ? 'Серийный номер ' + serial : t.serialMissing;
