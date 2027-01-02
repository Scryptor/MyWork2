// The view of the orders list (spec 6.1): quick filters or an item of «Требуют внимания», the list
// filter, «Фильтры ▾», the client, the sort. The view lives in the address, so back and forward and
// «Мои виды» work; here it is read, written and turned into the server's query.
import type { HandoffDetailsQuery } from '$api/HandoffDetailsQuery';
import type { HandoffPerson } from '$api/HandoffPerson';
import type { HandoffStamp } from '$api/HandoffStamp';
import type { Order } from '$api/Order';
import type { OrderListItem } from '$api/OrderListItem';
import type { OrderListQuery } from '$api/OrderListQuery';
import type { OrderSettlement } from '$api/OrderSettlement';
import type { OrderSummary } from '$api/OrderSummary';
import type { Permission } from '$api/Permission';
import type { Status } from '$api/Status';
import type { StatusKind } from '$api/StatusKind';
import type { WarrantyTerm } from '$api/WarrantyTerm';
import {
	formatDate,
	formatFull,
	parseLocalDateTime,
	type LocalDateTime
} from '#lib/format/date.js';
import { adjustmentAmount, formatMoney } from '#lib/format/money.js';
import { ru } from '#lib/i18n/ru.js';
import type { SortState } from '#lib/ui/table/types.js';
import {
	ORDER_COLUMN_IDS,
	SORT_FIELD,
	canShowOrderColumn,
	isDetailColumn,
	type DetailColumnId
} from './columns.js';

export type AttentionKey = 'call' | 'parts' | 'longDiagnostics' | 'longReady';
export const ATTENTION_KEYS: readonly AttentionKey[] = [
	'call',
	'parts',
	'longDiagnostics',
	'longReady'
];

/** Days `YYYY-MM-DD`, both ends included; null is an open end. */
export type Period = [string | null, string | null];

export interface OrderFilters {
	deviceType?: string;
	brand?: string;
	/** A master user; the filter of a saved view of the old kind has the name in `master`. */
	masterId?: number;
	master?: string;
	receiver?: string;
	issuer?: string;
	pointId?: number;
	statusIds?: number[];
	received?: Period;
	issued?: Period;
	needCall?: boolean;
	needParts?: boolean;
	zeroExpenses?: boolean;
	withoutMaster?: boolean;
	withoutWork?: boolean;
}

export interface OrdersView {
	/** Быстрые фильтры по группам или номерам статусов. Несколько фильтров объединяются. */
	chips: string[];
	attention: AttentionKey | null;
	query: string;
	filters: OrderFilters;
	sort: SortState;
	columns?: string[];
	clientId: number | null;
	/** Отбор из отчёта относится к операциям, а не к датам и точке в карточке. */
	handoff?: Omit<HandoffDetailsQuery, 'limit' | 'offset'> & { reportSearch: string };
	/** Сообщение о снятом отборе действует только для исходной ссылки. */
	handoffUnavailable?: boolean;
}

export const handoffPersonKey = (person: HandoffPerson) => String(person.user_id ?? 'open');

export function handoffName(person: HandoffPerson | null): string {
	if (!person) return '—';
	return person.user_id === null ? ru.orders.openMode : person.name;
}

/** У одноимённых сотрудников сохраняем различие и в отчёте, и в фильтрах. */
export function handoffPersonLabels(people: readonly HandoffPerson[]): Map<string, string> {
	const counts = new Map<string, number>();
	for (const person of people) {
		const name = handoffName(person);
		counts.set(name, (counts.get(name) ?? 0) + 1);
	}
	return new Map(
		people.map((person) => {
			const name = handoffName(person);
			const duplicate = person.user_id !== null && counts.get(name)! > 1;
			return [handoffPersonKey(person), duplicate ? `${name} № ${person.user_id}` : name];
		})
	);
}

export const personFallback = (key: string) => (key === 'open' ? ru.orders.openMode : `№ ${key}`);

/** Дату действия дописываем только при расхождении с датой самой карточки. */
export function handoffLabel(
	label: string,
	stamp: HandoffStamp | null,
	date: string | null
): string {
	const name = `${label}: ${handoffName(stamp)}`;
	if (!stamp) return name;
	const day = formatDate(stamp.at);
	return date && formatDate(date) === day ? name : `${name} · ${day}`;
}

/** Обратно ведём на ту же страницу отчёта. В адресе хранится только строка параметров. */
export function handoffOrdersHref(query: HandoffDetailsQuery, back: string): `orders?${string}` {
	const reportSearch = back.split('?')[1] ?? 'tab=handoffs';
	return `orders?${viewToSearch({
		...defaultView(),
		chips: ['all'],
		handoff: { ...query, reportSearch }
	})}`;
}

export const DEFAULT_SORT: SortState = { columnId: 'received', descending: true };
const DEFAULT_CHIP = 'current';

/** «Текущие» по дате приёма, сначала новые. */
export function defaultView(): OrdersView {
	return {
		chips: [DEFAULT_CHIP],
		attention: null,
		query: '',
		filters: {},
		sort: { ...DEFAULT_SORT },
		clientId: null
	};
}

type StatusGroup = 'current' | 'work' | 'issued';

const isId = (c: string) => /^[1-9]\d*$/.test(c);
const isGroup = (c: string): c is StatusGroup => c === 'current' || c === 'work' || c === 'issued';
const isChip = (c: string) => isGroup(c) || c === 'all' || isId(c);

/** Архивные статусы учитываем в группах, даже когда у них нет своей кнопки. */
function inGroup(group: StatusGroup, kind: StatusKind): boolean {
	if (group === 'current') return kind !== 'issued';
	if (group === 'issued') return kind === 'issued';
	return kind === 'open' || kind === 'diagnostics';
}

export function orderGroupCount(
	group: StatusGroup,
	summary: OrderSummary | null,
	statuses: readonly Status[]
): number | undefined {
	if (!summary) return undefined;
	const kinds = new Map(statuses.map((s) => [s.id, s.kind]));
	let total = 0;
	for (const { status_id, count } of summary.by_status) {
		const kind = kinds.get(status_id);
		// В сводке уже может быть новый статус другой станции. До загрузки его вида итог неизвестен.
		if (!kind) return undefined;
		if (inGroup(group, kind)) total += count;
	}
	return total;
}

function chipsQuery(
	chips: readonly string[],
	statuses: readonly Status[]
): Pick<OrderListQuery, 'status_ids' | 'issued'> {
	if (chips.length === 0 || chips.includes('all')) return {};
	if (chips.includes('current')) {
		if (chips.includes('issued')) return {};
		// «В работе» входит в «Текущие». Перечень статусов нужен только при выборе отдельных статусов.
		if (!chips.some(isId)) return { issued: 'in_service' };
	}
	if (chips.length === 1 && chips[0] === 'issued') return { issued: 'issued' };
	const ids = new Set<number>();
	for (const c of chips) {
		if (isGroup(c)) {
			for (const s of statuses) if (inGroup(c, s.kind)) ids.add(s.id);
		} else if (isId(c)) ids.add(Number(c));
	}
	return ids.size > 0 ? { status_ids: [...ids] } : {};
}

const sortable = (columnId: string) => Object.hasOwn(SORT_FIELD, columnId);

const dayStart = (d: string | null | undefined) => (d ? `${d}T00:00:00` : undefined);
const dayEnd = (d: string | null | undefined) => (d ? `${d}T23:59:59` : undefined);

/**
 * The server's query of a view. «Требуют внимания» takes the place of the quick filters, and so do the
 * statuses of «Фильтры». The point of the top bar and the point of «Фильтры» are one field: the
 * filter wins. Paging is added by the list.
 */
export function viewToQuery(
	v: OrdersView,
	statuses: readonly Status[],
	pointId: number | null
): OrderListQuery {
	const f = v.filters;
	const q: OrderListQuery = {
		query: v.query.trim() || undefined,
		status_ids: undefined,
		issued: undefined,
		need_call: f.needCall,
		need_parts: f.needParts,
		zero_expenses: f.zeroExpenses,
		without_master: f.withoutMaster,
		without_work: f.withoutWork,
		overdue_diagnostics: undefined,
		stale_ready: undefined,
		service_point_id: f.pointId ?? (v.handoff ? undefined : (pointId ?? undefined)),
		client_id: v.clientId ?? undefined,
		device_type: f.deviceType || undefined,
		brand: f.brand || undefined,
		master: f.withoutMaster ? undefined : f.master || undefined,
		master_user_id: f.withoutMaster ? undefined : f.masterId,
		receiver: f.receiver,
		issuer: f.issuer,
		handoff_person: v.handoff?.person,
		handoff_side: v.handoff?.side,
		handoff_point_id: v.handoff?.point_id,
		handoff_device_type: v.handoff?.device_type,
		handoff_from: v.handoff?.from,
		handoff_to: v.handoff?.to,
		received_from: dayStart(f.received?.[0]),
		received_to: dayEnd(f.received?.[1]),
		issued_from: dayStart(f.issued?.[0]),
		issued_to: dayEnd(f.issued?.[1]),
		sort: sortable(v.sort.columnId) ? SORT_FIELD[v.sort.columnId] : 'received_at',
		descending: v.sort.descending
	};
	if (v.attention === 'call') Object.assign(q, { need_call: true, issued: 'in_service' });
	else if (v.attention === 'parts') Object.assign(q, { need_parts: true, issued: 'in_service' });
	else if (v.attention === 'longDiagnostics') q.overdue_diagnostics = true;
	else if (v.attention === 'longReady') q.stale_ready = true;
	else if (!f.statusIds?.length) Object.assign(q, chipsQuery(v.chips, statuses));
	if (f.statusIds?.length) q.status_ids = [...f.statusIds];
	return q;
}

// The address: short fixed names, defaults left out, lists comma-separated.

const DAY = /^\d{4}-\d{2}-\d{2}$/;
const isDay = (s: string | null): s is string =>
	s !== null && DAY.test(s) && parseLocalDateTime(s) !== null;
const positive = (s: string | null): number | undefined =>
	s !== null && isId(s) ? Number(s) : undefined;
const flag = (s: string | null): boolean | undefined =>
	s === '1' ? true : s === '0' ? false : undefined;
const text = (s: string | null): string | undefined => (s ? s : undefined);
const personKey = (s: string | null) => (s && (s === 'open' || isId(s)) ? s : undefined);

function period(from: string | null, to: string | null): Period | undefined {
	const p: Period = [isDay(from) ? from : null, isDay(to) ? to : null];
	return p[0] === null && p[1] === null ? undefined : p;
}

/** Only the keys that are set: an empty filter is `{}`. */
function compact(f: OrderFilters): OrderFilters {
	return Object.fromEntries(
		Object.entries(f).filter(([, value]) => value !== undefined)
	) as OrderFilters;
}

/** Список передаёт права пользователя. В боковой панели сравниваются исходные адреса видов. */
export function viewFromSearch(
	p: Pick<URLSearchParams, 'get'>,
	permissions?: readonly Permission[]
): OrdersView {
	const v = defaultView();
	const chips = p.get('chips');
	if (chips === '') v.chips = [];
	else if (chips !== null) {
		const list = [...new Set(chips.split(',').filter(isChip))];
		if (list.length > 0) v.chips = list;
	}
	v.attention = ATTENTION_KEYS.find((k) => k === p.get('attention')) ?? null;
	v.query = p.get('q') ?? '';
	v.clientId = positive(p.get('client')) ?? null;
	const person = personKey(p.get('handoff_person'));
	if (person && permissions && !permissions.includes('reports_view')) {
		v.handoffUnavailable = true;
	} else if (person) {
		const side = p.get('handoff_side');
		const from = p.get('handoff_from');
		const to = p.get('handoff_to');
		v.handoff = {
			person,
			side: side === 'intake' || side === 'issue' ? side : undefined,
			point_id: positive(p.get('handoff_point_id')),
			device_type: text(p.get('handoff_device_type')),
			from: isDay(from) ? from : undefined,
			to: isDay(to) ? to : undefined,
			reportSearch: p.get('handoff_back') || 'tab=handoffs'
		};
	}
	const columns = new Set((p.get('columns') ?? '').split(','));
	const allowed = (id: string) => !permissions || canShowOrderColumn(id, permissions);
	const visible = ORDER_COLUMN_IDS.filter((id) => columns.has(id) && allowed(id));
	if (visible.length) v.columns = visible;
	const sort = p.get('sort');
	if (sort === null || (sortable(sort) && allowed(sort))) {
		v.sort.columnId = sort ?? DEFAULT_SORT.columnId;
		v.sort.descending = flag(p.get('desc')) ?? DEFAULT_SORT.descending;
	}
	const statusIds = (p.get('st') ?? '').split(',').flatMap((s) => positive(s) ?? []);
	const withoutMaster = p.get('without_master') === '1' || undefined;
	v.filters = compact({
		deviceType: text(p.get('type')),
		brand: text(p.get('brand')),
		master: withoutMaster ? undefined : text(p.get('master')),
		masterId: withoutMaster ? undefined : positive(p.get('master_id')),
		receiver: personKey(p.get('receiver')),
		issuer: personKey(p.get('issuer')),
		pointId: positive(p.get('point')),
		statusIds: statusIds.length > 0 ? [...new Set(statusIds)] : undefined,
		received: period(p.get('rf'), p.get('rt')),
		issued: period(p.get('if'), p.get('it')),
		needCall: flag(p.get('call')),
		needParts: flag(p.get('parts')),
		zeroExpenses: p.get('zero_expenses') === '1' || undefined,
		withoutMaster,
		withoutWork: p.get('without_work') === '1' || undefined
	});
	return v;
}

/** The search part of the address without `?`; the default view is ''. Commas stay readable. */
export function viewToSearch(v: OrdersView): string {
	const out: [string, string][] = [];
	const put = (key: string, value: string | number | undefined | null) => {
		if (value !== undefined && value !== null) out.push([key, String(value)]);
	};
	if (v.chips.length !== 1 || v.chips[0] !== DEFAULT_CHIP) put('chips', v.chips.join(','));
	put('attention', v.attention);
	if (v.query !== '') put('q', v.query);
	put('client', v.clientId);
	if (v.handoff) {
		put('handoff_person', v.handoff.person);
		put('handoff_side', v.handoff.side);
		put('handoff_point_id', v.handoff.point_id);
		put('handoff_device_type', v.handoff.device_type);
		put('handoff_from', v.handoff.from);
		put('handoff_to', v.handoff.to);
		put('handoff_back', v.handoff.reportSearch);
	}
	if (v.columns?.length) put('columns', v.columns.join(','));
	if (v.sort.columnId !== DEFAULT_SORT.columnId || v.sort.descending !== DEFAULT_SORT.descending) {
		put('sort', v.sort.columnId);
		put('desc', v.sort.descending ? 1 : 0);
	}
	const f = v.filters;
	put('type', f.deviceType || undefined);
	put('brand', f.brand || undefined);
	if (!f.withoutMaster) {
		put('master', f.master || undefined);
		put('master_id', f.masterId);
	}
	put('receiver', f.receiver);
	put('issuer', f.issuer);
	put('point', f.pointId);
	if (f.statusIds?.length) put('st', f.statusIds.join(','));
	put('rf', f.received?.[0]);
	put('rt', f.received?.[1]);
	put('if', f.issued?.[0]);
	put('it', f.issued?.[1]);
	if (f.needCall !== undefined) put('call', f.needCall ? 1 : 0);
	if (f.needParts !== undefined) put('parts', f.needParts ? 1 : 0);
	if (f.zeroExpenses) put('zero_expenses', 1);
	if (f.withoutMaster) put('without_master', 1);
	if (f.withoutWork) put('without_work', 1);
	return out
		.map(([key, value]) => `${key}=${encodeURIComponent(value).replace(/%2C/g, ',')}`)
		.join('&');
}

// Changes of the view.

/** The quick filters chosen: «Требуют внимания» and the statuses of «Фильтры» give way. */
export function withChips(v: OrdersView, chips: string[]): OrdersView {
	const filters = { ...v.filters };
	delete filters.statusIds;
	return { ...v, chips, attention: null, filters };
}

/** The chips shown pressed: none while «Требуют внимания» or the statuses of «Фильтры» decide. */
export function displayedChips(v: OrdersView): string[] {
	return v.attention !== null || v.filters.statusIds?.length ? [] : v.chips;
}

/** Anything narrower than the default view (the sort is not a filter). */
export function hasFilters(v: OrdersView): boolean {
	return viewToSearch({ ...v, sort: DEFAULT_SORT, columns: undefined }) !== '';
}

/** «Сбросить фильтры»: the default view, in the same sort. */
export function resetFilters(v: OrdersView): OrdersView {
	return { ...defaultView(), sort: { ...v.sort }, ...(v.columns ? { columns: v.columns } : {}) };
}

export interface AppliedFilter {
	id: keyof OrderFilters | 'client' | 'handoff';
	label: string;
}

export interface AppliedContext {
	statusName: (id: number) => string | undefined;
	pointName: (id: number) => string | undefined;
	/** The name of a master user; before the masters are loaded it is unknown. */
	masterName?: (id: number) => string | undefined;
	people?: ReadonlyMap<string, string>;
	/** null while the client is being loaded. */
	clientName: string | null;
}

function periodText(p: Period): string {
	const [from, to] = p.map((d) => (d ? formatDate(d) : null));
	if (from && to) return `${from} – ${to}`;
	return from ? `${ru.orders.from} ${from}` : `${ru.orders.to} ${to ?? ''}`;
}

const flagLabel = (name: string, on: boolean) => (on ? name : `${name}: ${ru.orders.no}`);

/** The chips with «✕» under the filter row: the client and what was chosen in «Фильтры». */
export function appliedFilters(v: OrdersView, ctx: AppliedContext): AppliedFilter[] {
	const t = ru.orders;
	const f = v.filters;
	const out: AppliedFilter[] = [];
	const person = (key: string) => ctx.people?.get(key) ?? personFallback(key);
	if (v.handoff) {
		const h = v.handoff;
		const side = h.side ? ru.reports[h.side] : ru.reports.handoffs;
		const label = [
			`${side}: ${person(h.person)}`,
			h.from || h.to ? periodText([h.from ?? null, h.to ?? null]) : '',
			h.point_id ? (ctx.pointName(h.point_id) ?? `№ ${h.point_id}`) : ru.app.allPoints,
			h.device_type
		]
			.filter(Boolean)
			.join(' · ');
		out.push({ id: 'handoff', label });
	}
	if (v.clientId !== null)
		out.push({ id: 'client', label: `${t.client}: ${ctx.clientName ?? '…'}` });
	if (f.deviceType) out.push({ id: 'deviceType', label: `${t.deviceType}: ${f.deviceType}` });
	if (f.brand) out.push({ id: 'brand', label: `${t.brand}: ${f.brand}` });
	if (f.receiver) out.push({ id: 'receiver', label: `${t.receiver}: ${person(f.receiver)}` });
	if (f.masterId !== undefined) {
		const name = ctx.masterName?.(f.masterId) ?? `№ ${f.masterId}`;
		out.push({ id: 'masterId', label: `${t.master}: ${name}` });
	}
	if (f.master) out.push({ id: 'master', label: `${t.master}: ${f.master}` });
	if (f.issuer) out.push({ id: 'issuer', label: `${t.issuer}: ${person(f.issuer)}` });
	if (f.pointId !== undefined) {
		out.push({
			id: 'pointId',
			label: `${t.point}: ${ctx.pointName(f.pointId) ?? `№ ${f.pointId}`}`
		});
	}
	if (f.statusIds?.length) {
		const names = f.statusIds.map((id) => ctx.statusName(id) ?? `№ ${id}`).join(', ');
		out.push({
			id: 'statusIds',
			label: `${f.statusIds.length === 1 ? t.status : t.statuses}: ${names}`
		});
	}
	if (f.received) out.push({ id: 'received', label: `${t.received}: ${periodText(f.received)}` });
	if (f.issued) out.push({ id: 'issued', label: `${t.issuedAt}: ${periodText(f.issued)}` });
	if (f.needCall !== undefined) {
		out.push({ id: 'needCall', label: flagLabel(ru.flags.needCall, f.needCall) });
	}
	if (f.needParts !== undefined) {
		out.push({ id: 'needParts', label: flagLabel(ru.flags.needParts, f.needParts) });
	}
	if (f.zeroExpenses) out.push({ id: 'zeroExpenses', label: t.zeroExpenses(formatMoney(0)) });
	if (f.withoutMaster) out.push({ id: 'withoutMaster', label: t.withoutMaster });
	if (f.withoutWork) out.push({ id: 'withoutWork', label: t.withoutWork });
	return out;
}

export function withoutFilter(v: OrdersView, id: AppliedFilter['id']): OrdersView {
	if (id === 'client') return { ...v, clientId: null };
	if (id === 'handoff') {
		const next = { ...v };
		delete next.handoff;
		return next;
	}
	const filters = { ...v.filters };
	delete filters[id];
	return { ...v, filters };
}

// Quick filters.

export interface QuickFilterItem {
	id: string;
	label: string;
	count?: number;
	color?: string;
	/** A status of the «Выдан» kind: listed in «Ещё» under its own heading. */
	issued?: boolean;
}

/**
 * Quick filters (spec 6.1): «Текущие», «В работе», every active status in its order with its count,
 * «Выданные» (the sum of the issued statuses), «Все». Statuses without orders and issued statuses go to `more`.
 * Before the summary comes there are no counts and nothing is hidden for being empty.
 */
export function quickFilterItems(
	statuses: readonly Status[],
	summary: OrderSummary | null
): { main: QuickFilterItem[]; more: QuickFilterItem[] } {
	const counts = new Map((summary?.by_status ?? []).map((c) => [c.status_id, c.count]));
	const countOf = (id: number) => (summary ? (counts.get(id) ?? 0) : undefined);
	const groupCount = (group: StatusGroup) => orderGroupCount(group, summary, statuses);
	const main: QuickFilterItem[] = [
		{ id: 'current', label: ru.orders.current, count: groupCount('current') },
		{ id: 'work', label: ru.orders.inWork, count: groupCount('work') }
	];
	const more: QuickFilterItem[] = [];
	const listed = statuses.filter((s) => !s.archived).sort((a, b) => a.sort_order - b.sort_order);
	for (const s of listed) {
		const entry: QuickFilterItem = {
			id: String(s.id),
			label: s.name,
			count: countOf(s.id),
			color: s.color
		};
		if (s.kind === 'issued') more.push({ ...entry, issued: true });
		else if (entry.count === 0) more.push(entry);
		else main.push(entry);
	}
	main.push(
		{ id: 'issued', label: ru.orders.issued, count: groupCount('issued') },
		{ id: 'all', label: ru.orders.all }
	);
	return { main, more };
}

/**
 * The «Ещё» menu: statuses without orders first, then the issued ones under their heading.
 * Empty when the only thing left would be one issued status: «Выданные» already covers it.
 */
export function moreFilterMenu(
	more: readonly QuickFilterItem[],
	selected: readonly string[]
): ({ item: QuickFilterItem } | { heading: string })[] {
	const rest = more.filter((i) => !selected.includes(i.id));
	const plain = rest.filter((i) => !i.issued);
	const issued = rest.filter((i) => i.issued);
	if (plain.length === 0 && issued.length <= 1) return [];
	return [
		...plain.map((item) => ({ item })),
		...(issued.length > 0 ? [{ heading: ru.orders.issuedByStatus }] : []),
		...issued.map((item) => ({ item }))
	];
}

// Cells.

/** Префикс «№» необязателен. Начальные нули относятся к номеру партнёра. */
export function orderNumberQuery(query: string): string {
	return query
		.trim()
		.replace(/(^|\s)№+\s*/gu, '$1')
		.trim();
}

export function orderNumberBadges(
	order: Pick<OrderListItem, 'id' | 'partner_order_number'>,
	query: string
) {
	const badges = [];
	const text = orderNumberQuery(query);
	const id = String(order.id);
	if (text === id || (/\p{L}/u.test(text) && text.split(/\s+/).includes(id))) {
		badges.push({ text: ru.orders.ownNumber, tone: 'accent' as const });
	}
	if (order.partner_order_number) {
		badges.push({
			text: ru.orders.partnerNumber(order.partner_order_number),
			tone: 'info' as const
		});
	}
	return badges;
}

/** «Устройство» of the table: brand and model, or the type when both are empty. */
export function deviceOf(o: Pick<OrderListItem, 'brand' | 'model' | 'device_type'>): string {
	return [o.brand, o.model].filter(Boolean).join(' ') || o.device_type;
}

/** «6 000–7 000», «6 000» or '' without an estimate. */
export function estimateText(
	o: Pick<OrderListItem, 'estimate_from' | 'estimate_to'>,
	withCurrency = false
): string {
	const [from, to] = [o.estimate_from, o.estimate_to].filter((v): v is number => v !== null);
	if (from === undefined) return '';
	const last = formatMoney(to ?? from, withCurrency ? undefined : { currency: null });
	return to === undefined || to === from
		? last
		: `${formatMoney(from, { currency: null })}–${last}`;
}

/** Подпись о расчёте не заменяет оценку. Сортировка «Суммы» берёт ту же цену. */
export function orderAmountText(row: OrderListItem): string {
	const total = orderTotal(row);
	if (total !== null) return formatMoney(total);
	const estimate = estimateText(row);
	return estimate ? `≈ ${estimate}` : '—';
}

/** Поля списка, которые можно взять прямо из карточки без запросов к складу, кассе и отчётам. */
export function orderDetailsFromCard(o: Order) {
	return {
		color: o.color,
		device_condition: o.device_condition,
		completeness: o.completeness,
		work_done: o.work_done,
		internal_comment: o.internal_comment,
		warranty: o.warranty,
		warranty_state: o.device?.warranty_state ?? null,
		pickup_point_id: o.pickup_point_id === null ? o.service_point_id : o.pickup_point_id,
		client_part:
			o.client_part_info === undefined && o.client_part !== undefined
				? o.client_part === null
					? null
					: { name: o.client_part, pending: false }
				: o.client_part_info,
		updated_at: o.updated_at,
		extra_costs: o.extra_costs
	} satisfies Partial<OrderListItem['details']>;
}

type PointName = (id: number) => string;
type ColumnRow = Omit<OrderListItem, 'details'> & { details: Partial<OrderListItem['details']> };
type ColumnValue = (row: ColumnRow, pointName: PointName) => string | number | null | undefined;

const moneyText = (value: number | null | undefined) => (value == null ? null : formatMoney(value));

/** У прежнего сервера нет details. Взятые из основной строки поля доступны и тогда. */
const detailValues: Record<DetailColumnId, ColumnValue> = {
	brand: (o) => o.brand,
	model: (o) => o.model,
	color: (o) => o.details?.color,
	device_condition: (o) => o.details?.device_condition,
	completeness: (o) => o.details?.completeness,
	client_address: (o) => o.details?.client_address,
	client_source: (o) => o.details?.client_source,
	work_done: (o) => o.details?.work_done,
	internal_comment: (o) => o.details?.internal_comment,
	warranty: (o) => o.details?.warranty,
	estimate: (o) => estimateText(o, true),
	final_price: (o) => moneyText(o.final_price),
	discount: (o) => formatMoney(o.discount),
	urgency_fee: (o) => formatMoney(o.urgency_fee),
	need_parts: (o) => (o.need_parts ? ru.order.yes : ru.order.no),
	extra_costs: (o) => moneyText(o.details?.extra_costs),
	parts_cost: (o) => moneyText(o.details?.parts_cost),
	costs: (o) => moneyText(o.details?.costs),
	profit: (o) => moneyText(o.details?.profit),
	master_pay: (o) => moneyText(o.details?.master_pay),
	prepaid_on: (o) => o.details?.prepaid_on && formatDate(o.details.prepaid_on),
	last_payment_on: (o) => o.details?.last_payment_on && formatDate(o.details.last_payment_on),
	payment_method: (o) => {
		const d = o.details;
		if (!d?.last_payment_on) return null;
		return ru.order.payments.methods[d.payment_method ?? 'unknown'];
	},
	storage: (o) => o.details?.storage,
	pickup_point: (o, pointName) => {
		const id = o.details?.pickup_point_id;
		return id == null ? null : pointName(id) || ru.order.pointNumber(id);
	},
	repair_days: (o) => o.details?.repair_days,
	status_days: (o) => o.details?.status_days,
	partner_order_number: (o) => o.partner_order_number,
	client_part: (o) => {
		const info = o.details?.client_part;
		if (!info) return null;
		const stage = info.pending ? ru.orderParts.clientOrdered : ru.orderParts.clientDelivered;
		return [stage, info.name].filter(Boolean).join(' · ');
	},
	warranty_state: (o) => o.details?.warranty_state && ru.devices[o.details.warranty_state],
	updated_at: (o) => o.details?.updated_at && formatFull(o.details.updated_at)
};

/** Ноль дней или рублей отличаем от неизвестного значения. */
export function orderColumnText(id: string, row: ColumnRow, pointName: PointName): string {
	if (!isDetailColumn(id)) return '—';
	const value = detailValues[id](row, pointName);
	return String(value ?? '').trim() || '—';
}

/** «Без гарантии» by the term the server derived from the text: «0 мес» and «0 дней» alike. */
export function isNoWarranty(o: { warranty_term: WarrantyTerm | null }): boolean {
	return o.warranty_term?.value === 0;
}

/** The warranty «Выдать» starts with: the order's own, the default of the settings when it has none. */
export function issueWarranty(
	o: { warranty: string; warranty_term: WarrantyTerm | null; device?: Order['device'] },
	fallback: string
): string {
	if (o.device?.warranty_state === 'covered' || o.device?.warranty_state === 'extras')
		return o.warranty;
	return o.warranty.trim() !== '' || isNoWarranty(o) ? o.warranty : fallback;
}

const DAY_MS = 86_400_000;
const asMillis = (t: LocalDateTime) =>
	Date.UTC(t.year, t.month - 1, t.day, t.hour, t.minute, t.second);

/** The clock at «Статус»: in diagnostics and received more than `days` days before `now`. */
export function isOverdueDiagnostics(
	o: Pick<OrderListItem, 'received_at'>,
	kind: StatusKind | undefined,
	now: LocalDateTime,
	days: number
): boolean {
	if (kind !== 'diagnostics') return false;
	const t = parseLocalDateTime(o.received_at);
	return t !== null && asMillis(t) < asMillis(now) - days * DAY_MS;
}

// «Мои виды».

export interface SavedView {
	name: string;
	/** Адрес вида с явно указанным быстрым фильтром. */
	search: string;
}

/** В старых видах отсутствие chips означало «В работе». У новых явно сохраняем «Текущие». */
export function savedViewSearch(search: string, fallback: StatusGroup = DEFAULT_CHIP): string {
	if (new URLSearchParams(search).has('chips')) return search;
	return search ? `chips=${fallback}&${search}` : `chips=${fallback}`;
}

/** Stored views; anything that is not a named view is dropped. */
export function parseSavedViews(raw: string | null): SavedView[] {
	let data: unknown;
	try {
		data = raw === null ? [] : JSON.parse(raw);
	} catch {
		return [];
	}
	if (!Array.isArray(data)) return [];
	return data.flatMap((x: unknown) => {
		if (typeof x !== 'object' || x === null) return [];
		const { name, search } = x as Record<string, unknown>;
		return typeof name === 'string' && name.trim() !== '' && typeof search === 'string'
			? [{ name, search: savedViewSearch(search, 'work') }]
			: [];
	});
}

type OrderPrice = Partial<Pick<Order, 'settlement'>> &
	(
		| Pick<Order, 'final_price' | 'discount_rule' | 'urgency_rule'>
		| (Pick<OrderListItem, 'final_price' | 'discount'> &
				Partial<Pick<OrderListItem, 'urgency_fee'>>)
	);

/** В карточке берём правила из текущего ввода, в списке — уже рассчитанные суммы. */
export function orderTotal(o: OrderPrice): number | null {
	const price = o.final_price;
	if (price === null) return null;
	const gross =
		price + ('urgency_rule' in o ? adjustmentAmount(o.urgency_rule, price) : (o.urgency_fee ?? 0));
	const discount = 'discount_rule' in o ? adjustmentAmount(o.discount_rule, price) : o.discount;
	return gross - Math.min(discount, Math.max(gross, 0)) - (o.settlement?.waiver ?? 0);
}

/** Остаток по заказу в копейках. Отрицательная сумма означает переплату. */
export function remaining(o: OrderPrice, paid: number): number | null {
	return settlementBalance(orderTotal(o), paid, o.settlement);
}

/** На дату сверки все поступления до неё уже включены в подтверждённый долг. */
export function settlementBalance(
	total: number | null,
	paid: number | null,
	settlement?: OrderSettlement | null
): number | null {
	if (total === null || paid === null || settlement?.kind === 'historical') return null;
	if (settlement?.kind === 'verified_history')
		return settlement.verified_debt - (paid - settlement.verified_paid);
	return total - paid;
}

export function needsReview(s: OrderSettlement | null | undefined, balance: number | null) {
	if (!s) return false;
	if (balance === null) return s.kind !== 'open' && s.kind !== 'historical';
	return s.kind === 'review' || ((s.kind === 'settled' || s.kind === 'waived') && balance > 0);
}

export function isDebt(s: OrderSettlement | undefined | null, balance: number | null) {
	return (
		balance !== null &&
		balance > 0 &&
		(s?.kind === 'collectible' || s?.kind === 'verified_history' || s?.kind === 'previous')
	);
}

/** Краткая подпись для списка, поиска и заказов клиента. */
export function settlementLabel(o: OrderPrice & Pick<Order, 'paid'>): string {
	const s = o.settlement;
	const t = ru.settlement;
	if (s?.kind === 'historical') return t.unknown;

	if (s?.kind === 'buyout') return t.buyout;
	if (o.paid === undefined) return '';
	const due = remaining(o, o.paid);
	if (needsReview(s, due)) return t.review;
	if (due === null) return '';
	if (due < 0) return `${ru.order.payments.overpaid} ${formatMoney(-due)}`;
	if (isDebt(s, due)) return `${ru.reports.debt} ${formatMoney(due)}`;
	return '';
}
