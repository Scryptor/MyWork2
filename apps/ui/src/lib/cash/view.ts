import type { CashKind } from '$api/CashKind';
import type { CashLine } from '$api/CashLine';
import type { CashGroup } from '$api/CashGroup';
import type { CashFilter } from '$api/CashFilter';
import type { Permission } from '$api/Permission';
import type { PaymentMethod } from '$api/PaymentMethod';
import { parseLocalDateTime } from '#lib/format/date.js';
import { ru } from '#lib/i18n/ru.js';
import { REPORT_PERIODS, periodRange, type PeriodKind } from '#lib/ui/period.js';

export const kinds: Record<CashKind, string> = {
	payment: 'Оплата заказа',
	payment_cancel: 'Отмена платежа',
	income: 'Приход',
	expense: 'Расход',
	transfer: 'Перемещение',
	reverse: 'Отмена операции',
	opening: 'Начальный остаток',
	legacy_adjustment: 'Сверка предоплат MyWork 2',
	refund: 'Возврат клиенту',
	shift_open: 'Открытие смены',
	shift_close: 'Закрытие смены'
};
export function availableKinds(legacy: boolean) {
	return (Object.keys(kinds) as CashKind[]).filter((k) => legacy || k !== 'legacy_adjustment');
}
export const methods: Record<PaymentMethod | 'unknown', string> = ru.order.payments.methods;
export function operationLabel(row: CashLine) {
	if (row.kind === 'reverse' && row.order_id !== null) return 'Отмена возврата';
	return kinds[row.kind];
}
export const operationColumns = [
	['income', 'Приход'],
	['expense', 'Расход'],
	['transfer', 'Перемещения'],
	['adjustment', 'Корректировки']
] as const;
export const tabs = {
	journal: 'Журнал',
	by_method: 'По способам',
	by_point: 'По точкам',
	by_category: 'По статьям',
	by_employee: 'По сотрудникам'
};
export type Tab = keyof typeof tabs;
export interface CashView {
	point: number | null;
	period: PeriodKind;
	from: string | null;
	to: string | null;
	tab: Tab;
	method?: string;
	kind?: CashKind;
	category?: string;
	employee?: string;
	search?: string;
}

function day(v: string | null) {
	return v && /^\d{4}-\d{2}-\d{2}$/.test(v) && parseLocalDateTime(v) ? v : null;
}

export function viewFromSearch(
	p: Pick<URLSearchParams, 'get'>,
	fallback: number | null,
	legacy = true
): CashView {
	const period = REPORT_PERIODS.find((v) => v === p.get('period')) ?? 'month';
	const raw = p.get('p');
	const point =
		raw === 'all'
			? null
			: raw !== null && /^\d+$/.test(raw) && Number.isSafeInteger(Number(raw))
				? Number(raw)
				: fallback;
	return {
		period,
		point,
		from: period === 'custom' ? day(p.get('from')) : null,
		to: period === 'custom' ? day(p.get('to')) : null,
		tab: (Object.keys(tabs) as Tab[]).find((t) => t === p.get('tab')) ?? 'journal',
		method: Object.keys(methods).find((m) => m === p.get('method')),
		kind: availableKinds(legacy).find((k) => k === p.get('kind')),
		category: p.get('category') ?? undefined,
		employee: p.get('employee') ?? undefined,
		search: p.get('q') || undefined
	};
}

export function viewToSearch(v: CashView): string {
	const p = new URLSearchParams();
	p.set('p', v.point === null ? 'all' : String(v.point));
	if (v.tab !== 'journal') p.set('tab', v.tab);
	if (v.period !== 'month') p.set('period', v.period);
	if (v.period === 'custom') {
		if (v.from) p.set('from', v.from);
		if (v.to) p.set('to', v.to);
	}
	for (const key of ['category', 'employee', 'kind', 'method'] as const) {
		if (v[key] !== undefined) p.set(key, v[key]);
	}
	if (v.search) p.set('q', v.search);
	return p.toString();
}

export function bookQuery(v: CashView, today: string): CashFilter {
	const [from, to] = v.period === 'custom' ? [v.from, v.to] : periodRange(v.period, today);
	const query: CashFilter = {};
	if (from) query.from = from;
	if (to) query.to = to;
	if (v.point !== null) query.point_id = v.point;
	if (v.tab === 'journal') {
		if (v.method) query.method = v.method;
		if (v.kind) query.kind = v.kind;
		if (v.search?.trim()) query.search = v.search.trim();
		if (v.category !== undefined) query.category = v.category;
		if (v.employee !== undefined) query.employee = v.employee;
	}
	return query;
}

export function clearFilters(view: CashView): CashView {
	const { point, period, from, to } = view;
	return { point, period, from, to, tab: 'journal' };
}

export function cashAccess(permissions: readonly Permission[], supported: boolean) {
	const view = !!supported && permissions.includes('cash_view');
	const income = view && permissions.includes('cash');
	const manage = view && permissions.includes('cash_manage');
	return {
		view,
		income,
		manage,
		refund: income && manage,
		export: view && permissions.includes('data_export')
	};
}

export function paymentPoint(supported: boolean, point: number | null) {
	return supported && point !== null ? { payment_point_id: point } : {};
}

export function methodClosing(rows: CashGroup[], method: string): number {
	return rows.find((row) => row.key === method)?.totals.closing ?? 0;
}
