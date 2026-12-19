// The view of «Отчёты»: the tab, the period, the grouping and the filters. It lives in the address like
// the other lists; `reportQuery` turns it into the server's query.
import type { HandoffReportQuery } from '$api/HandoffReportQuery';
import type { HandoffSide } from '$api/HandoffSide';
import type { MovesReportQuery } from '$api/MovesReportQuery';
import type { OrderReportQuery } from '$api/OrderReportQuery';
import type { ReportGroupBy } from '$api/ReportGroupBy';
import type { ReportStep } from '$api/ReportStep';
import type { StockReportFilter } from '$api/StockReportFilter';
import { daysInMonth, isoDay, parseLocalDateTime } from '#lib/format/date.js';
import { REPORT_PERIODS, periodRange, type PeriodKind } from '#lib/ui/period.js';

export type HandoffColumn = 'name' | 'received' | 'issued';

export interface ReportView {
	tab: 'orders' | 'handoffs' | 'moves' | 'debts' | 'receipts' | 'stock';
	person?: string;
	side?: HandoffSide;
	handoffSort?: { columnId: HandoffColumn; descending: boolean };
	handoffPage?: number;
	/** Клиент, для которого показана расшифровка долга. */
	clientId?: number;
	period: PeriodKind;
	/** The first and the last day of `custom`; other periods have no days of their own. */
	from: string | null;
	to: string | null;
	groupBy: ReportGroupBy;
	/** Дата выбранного столбика в отчёте по заказам. */
	point?: string;
	masterUserId?: number;
	servicePointId?: number;
	deviceType?: string;
	brand?: string;
	source?: string;
}

export const DEFAULT_PERIOD: PeriodKind = 'month';

/** The word of the address for each grouping; the master is the default and has none. */
const GROUP_PARAM: Record<Exclude<ReportGroupBy, 'master'>, string> = {
	service_point: 'point',
	device_type: 'type',
	brand: 'brand',
	source: 'source'
};

const positive = (s: string | null): number | undefined =>
	s !== null && /^[1-9]\d*$/.test(s) ? Number(s) : undefined;
const text = (s: string | null): string | undefined =>
	s !== null && s.trim() !== '' ? s : undefined;
const day = (s: string | null): string | null =>
	s !== null && /^\d{4}-\d{2}-\d{2}$/.test(s) && parseLocalDateTime(s) !== null ? s : null;

export function reportTab(tab: string | null): ReportView['tab'] {
	return tab === 'moves' ||
		tab === 'debts' ||
		tab === 'receipts' ||
		tab === 'handoffs' ||
		tab === 'stock'
		? tab
		: 'orders';
}

export function reportViewFromSearch(p: Pick<URLSearchParams, 'get'>): ReportView {
	const period = REPORT_PERIODS.find((k) => k === p.get('period')) ?? DEFAULT_PERIOD;
	const by = p.get('by');
	const groupBy =
		(Object.keys(GROUP_PARAM) as (keyof typeof GROUP_PARAM)[]).find((k) => GROUP_PARAM[k] === by) ??
		'master';
	const view: ReportView = {
		tab: reportTab(p.get('tab')),
		period,
		from: period === 'custom' ? day(p.get('from')) : null,
		to: period === 'custom' ? day(p.get('to')) : null,
		groupBy
	};
	const set = <K extends 'masterUserId' | 'servicePointId' | 'deviceType' | 'brand' | 'source'>(
		key: K,
		value: ReportView[K] | undefined
	) => {
		if (value !== undefined) view[key] = value;
	};
	set('masterUserId', positive(p.get('m')));
	set('servicePointId', view.tab === 'stock' && p.get('p') === '0' ? 0 : positive(p.get('p')));
	set('deviceType', text(p.get('t')));
	set('brand', text(p.get('b')));
	set('source', text(p.get('s')));
	const client = positive(p.get('client'));
	if (view.tab === 'debts' && client) view.clientId = client;
	const point = day(p.get('point'));
	if (view.tab === 'orders' && point) view.point = point;
	if (view.tab === 'handoffs') {
		const person = p.get('person');
		if (person && (person === 'open' || Number.isSafeInteger(positive(person))))
			view.person = person;
		const side = p.get('side');
		if (side === 'intake' || side === 'issue') view.side = side;
		const sort = p.get('sort') ?? '';
		const columnId = sort.replace(/^-/, '');
		if (columnId === 'name' || columnId === 'received' || columnId === 'issued') {
			view.handoffSort = { columnId, descending: sort.startsWith('-') };
		}
		const page = positive(p.get('page'));
		if (page && page > 1 && Number.isSafeInteger(page)) view.handoffPage = page;
	}
	return view;
}

/** The search part of the address without `?`; the default view is ''. */
export function reportViewToSearch(v: ReportView): string {
	const out: [string, string][] = [];
	if (v.tab !== 'orders') out.push(['tab', v.tab]);
	if (v.tab === 'debts' && v.clientId) out.push(['client', String(v.clientId)]);
	if (v.period !== DEFAULT_PERIOD) out.push(['period', v.period]);
	if (v.period === 'custom') {
		if (v.from !== null) out.push(['from', v.from]);
		if (v.to !== null) out.push(['to', v.to]);
	}
	if (v.groupBy !== 'master') out.push(['by', GROUP_PARAM[v.groupBy]]);
	if (v.masterUserId !== undefined) out.push(['m', String(v.masterUserId)]);
	if (v.servicePointId !== undefined && (v.servicePointId !== 0 || v.tab === 'stock'))
		out.push(['p', String(v.servicePointId)]);
	if (v.deviceType) out.push(['t', v.deviceType]);
	if (v.brand) out.push(['b', v.brand]);
	if (v.source) out.push(['s', v.source]);
	if (v.tab === 'orders' && v.point) out.push(['point', v.point]);
	if (v.tab === 'handoffs') {
		if (v.person) out.push(['person', v.person]);
		if (v.side) out.push(['side', v.side]);
		if (v.handoffSort) {
			const { columnId, descending } = v.handoffSort;
			out.push(['sort', (descending ? '-' : '') + columnId]);
		}
		if (v.handoffPage && v.handoffPage > 1) out.push(['page', String(v.handoffPage)]);
	}
	return out.map(([key, value]) => `${key}=${encodeURIComponent(value)}`).join('&');
}

/** The days of the period are known only to the screen: `today` is the enterprise's local day. */
export function reportQuery(v: ReportView, today: string): OrderReportQuery {
	const [from, to] = v.period === 'custom' ? [v.from, v.to] : periodRange(v.period, today);
	const q: OrderReportQuery = { group_by: v.groupBy };
	if (from !== null) q.from = from;
	if (to !== null) q.to = to;
	if (v.masterUserId !== undefined) q.master_user_id = v.masterUserId;
	if (v.servicePointId !== undefined) q.service_point_id = v.servicePointId;
	if (v.deviceType) q.device_type = v.deviceType;
	if (v.brand) q.brand = v.brand;
	if (v.source) q.source = v.source;
	return q;
}

/** Для перемещений и поступлений нужны только период и точка. */
export function movesQuery(v: ReportView, today: string): MovesReportQuery {
	const [from, to] = v.period === 'custom' ? [v.from, v.to] : periodRange(v.period, today);
	const q: MovesReportQuery = {};
	if (from !== null) q.from = from;
	if (to !== null) q.to = to;
	if (v.servicePointId !== undefined) q.service_point_id = v.servicePointId;
	return q;
}

/** Ноль — «Без точки», отсутствие фильтра — все точки. */
export function stockQuery(v: ReportView, today: string): StockReportFilter {
	const { service_point_id, ...period } = movesQuery(v, today);
	return service_point_id === undefined ? period : { ...period, point_id: service_point_id };
}

/** Учитывается точка операции, фильтры по мастеру, бренду и источнику здесь не действуют. */
export function handoffQuery(v: ReportView, today: string): HandoffReportQuery {
	const { service_point_id, ...period } = movesQuery(v, today);
	const q: HandoffReportQuery = period;
	if (service_point_id !== undefined) q.point_id = service_point_id;
	if (v.deviceType) q.device_type = v.deviceType;
	return q;
}

/** Пересечение столбика с выбранным периодом, с теми же фильтрами, что у графика. */
export function pointQuery(query: OrderReportQuery, step: ReportStep, start: string) {
	const day = parseLocalDateTime(start)!;
	const end = step === 'month' ? isoDay({ ...day, day: daysInMonth(day.year, day.month) }) : start;
	return {
		...query,
		from: query.from && query.from > start ? query.from : start,
		to: query.to && query.to < end ? query.to : end
	};
}
