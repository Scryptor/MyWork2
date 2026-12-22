import type { FinanceHistory } from '$api/FinanceHistory';
import type { FinanceMode } from '$api/FinanceMode';
import type { FinanceRule } from '$api/FinanceRule';
import type { FinancePeriod } from '$api/FinancePeriod';
import type { FinanceReserve } from '$api/FinanceReserve';
import type { OrderReportQuery } from '$api/OrderReportQuery';
import { formatDate, formatDateRange } from '#lib/format/date.js';
import { ru } from '#lib/i18n/ru.js';

type Dates = Pick<FinancePeriod, 'from' | 'to'>;
const t = ru.reports.finance;

export function hasShares(finance?: { periods: Pick<FinancePeriod, 'mode'>[] } | null) {
	return finance?.periods.some((p) => p.mode === 'shares') ?? false;
}

export function periodOn<T extends Dates>(periods: T[], day: string) {
	return periods.find((p) => (!p.from || p.from <= day) && (!p.to || p.to >= day));
}

export function rangeLabel({ from, to }: Partial<Dates>) {
	if (from && to) return formatDateRange(from, to);
	if (from) return t.since(formatDate(from));
	if (to) return t.until(formatDate(to));
	return t.allTime;
}

export function percent(bps: number) {
	return String(bps / 100).replace('.', ',') + ' %';
}

type DraftRule = {
	start: string | null;
	sourceDay: string;
	invalid: boolean;
	mode: FinanceMode;
	categories: string[];
	participants: { name: string; bps: number | null; invalid: boolean }[];
};
export type DraftReserve = {
	day: string | null;
	amount: number | null;
	point_id: number;
	name: string;
	invalidDay: boolean;
	invalidAmount: boolean;
	editing?: boolean;
};
export type Draft = { rule: DraftRule; reserves: DraftReserve[]; remove: boolean };

/** Для открытого начала не предлагаем менять всю историю. */
export function ruleDay(history: FinanceHistory, query: OrderReportQuery, today: string) {
	const end = query.to ?? today;
	if (!query.from) return end < today ? end : today;
	return (
		history.rules.findLast((r) => r.start >= query.from! && r.start <= end)?.start ?? query.from
	);
}

export function editRule(history: FinanceHistory, start: string): DraftRule {
	const active = history.rules.findLast((r) => r.start <= start);
	return {
		start,
		sourceDay: start,
		invalid: false,
		mode: active?.mode ?? 'orders',
		categories: [...(active?.categories ?? [])],
		participants: active?.participants.map((p) => ({ ...p, invalid: false })) ?? []
	};
}

function visible(r: FinanceReserve, q: OrderReportQuery) {
	return (
		(!q.from || r.day >= q.from) &&
		(!q.to || r.day <= q.to) &&
		(q.service_point_id === undefined || q.service_point_id === r.point_id)
	);
}

export function makeDraft(history: FinanceHistory, query: OrderReportQuery, today: string): Draft {
	return {
		rule: editRule(history, ruleDay(history, query, today)),
		remove: false,
		reserves: history.reserves
			.filter((r) => visible(r, query))
			.map((r) => ({ ...r, invalidDay: false, invalidAmount: false }))
	};
}

export function draftError(draft: Draft) {
	const r = draft.rule;
	if (!r.start || r.invalid) return t.checkDate;
	if (!draft.remove && r.mode === 'shares') {
		if (r.participants.reduce((total, x) => total + (x.bps ?? 0), 0) > 10000) return t.over;
		if (
			!r.participants.length ||
			r.participants.some((x) => x.invalid || x.bps === null || !x.name.trim())
		)
			return t.needParticipant;
	}
	if (
		draft.reserves.some(
			(x) =>
				!x.day ||
				x.invalidDay ||
				!x.name.trim() ||
				!x.amount ||
				x.invalidAmount ||
				x.point_id == null
		)
	)
		return t.checkReserve;
	return null;
}

function ruleValue({ start, mode, participants, categories }: DraftRule | FinanceRule) {
	return {
		start: start ?? '',
		mode,
		categories: [...categories].sort(),
		participants:
			mode === 'shares' ? participants.map((p) => ({ name: p.name.trim(), bps: p.bps ?? 0 })) : []
	};
}

/** Незаконченный ввод даты сам по себе не означает изменение процентов или статей. */
export function changedRule(history: FinanceHistory, rule: DraftRule) {
	const start = rule.start ?? rule.sourceDay;
	return (
		JSON.stringify(ruleValue({ ...rule, start })) !==
		JSON.stringify(ruleValue(editRule(history, start)))
	);
}

/** Сохраняем нетронутые даты и точки. Один резерв не создаёт лишнее правило на начало периода. */
export function historyWithDraft(
	base: FinanceHistory,
	query: OrderReportQuery,
	draft: Draft
): FinanceHistory {
	const rule = ruleValue(draft.rule);
	let rules = base.rules;
	if (draft.remove || changedRule(base, draft.rule)) {
		rules = rules.filter((r) => r.start !== rule.start);
		if (!draft.remove) rules.push(rule);
		rules.sort((a, b) => a.start.localeCompare(b.start));
	}
	const reserves = [
		...base.reserves.filter((r) => !visible(r, query)),
		...draft.reserves.map((r) => ({
			day: r.day ?? '',
			point_id: r.point_id,
			name: r.name.trim(),
			amount: r.amount ?? 0
		}))
	];
	reserves.sort(
		(a, b) =>
			a.day.localeCompare(b.day) ||
			a.point_id - b.point_id ||
			(a.name < b.name ? -1 : a.name > b.name ? 1 : 0)
	);
	return { version: base.version, rules, reserves };
}

/** Порядок полей JSON и порядок разовых резервов не меняют расчёт. */
export function historyKey(h: FinanceHistory, before?: string) {
	return JSON.stringify([
		h.rules.filter((r) => !before || r.start < before).map(ruleValue),
		h.reserves
			.filter((r) => !before || r.day < before)
			.map((r) => [r.day, r.point_id, r.name, r.amount])
			.sort()
	]);
}

export function changesPast(base: FinanceHistory, next: FinanceHistory, today: string) {
	return historyKey(base, today) !== historyKey(next, today);
}
