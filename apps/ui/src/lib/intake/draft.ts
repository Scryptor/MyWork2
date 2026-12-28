// The intake form without the view (spec 6.5): the draft kept on this device, what is required, the new
// order it becomes, and the checks of the right column.
import type { DeviceSelection } from '$api/DeviceSelection';
import type { DeviceSummary } from '$api/DeviceSummary';
import type { Checklist } from '$api/Checklist';
import { readChecklist, readTemplate } from '#lib/checklists/inspection.js';
import type { TemplateChange } from '#lib/checklists/intake-template.js';
import { modelDevice, publicationMode, sameComposition } from '#lib/checklists/suggestions.js';
import type { AppSettings } from '$api/AppSettings';
import type { Client } from '$api/Client';
import type { ClientRef } from '$api/ClientRef';
import { analysePhone, clientPhone, type PhoneDraft } from '#lib/format/phone-entry.js';
import { ru } from '#lib/i18n/ru.js';
import type { PaymentMethod } from '$api/PaymentMethod';
import { paymentPoint } from '#lib/cash/view.js';
import type { NewOrder } from '$api/NewOrder';
import type { Order } from '$api/Order';
import type { SerialKind } from '$api/SerialKind';
import type { Status } from '$api/Status';
import {
	formatTime,
	localDateTimeValue,
	parseLocalDateTime,
	paymentTime,
	type LocalDateTime
} from '#lib/format/date.js';
import { removeStorage, writeStorage } from '#lib/design/storage.js';
import { correctPersonalName } from '#lib/format/name.js';
import { phoneDigits, phoneKey } from '#lib/format/phone.js';
import { normalizeSearch } from '#lib/format/search.js';
import { isPattern } from '#lib/orders/pattern.js';
import type { IntakePrefill } from './intake.svelte.js';

/**
 * The order already accepted from a draft: its answer came while the sheet, opened again, was being
 * changed, so the draft stayed. It belongs to the key it was sent with.
 */
export interface AcceptedMark {
	/** The number of the order. */
	id: number;
	/** The key of the draft (and of the attempt) it was accepted with. */
	key: string;
	/** The client of that order: choosing another one makes a new draft of the form. */
	clientId: number;
}

/** The form of a new order as typed so far; money in kopecks. */
export interface IntakeDraft {
	/**
	 * The user who began the draft; null in a draft of before this field (it is claimed by the first user
	 * who opens it) and without sign-in. A draft of another user is not offered (`claimDraft`).
	 */
	owner: number | null;
	/**
	 * Made with the draft and kept with it: the photos wait on the server under it, and it is the key of
	 * the attempt (`request_key`), so «Принять» sent again gets the same order. A new draft, a new key.
	 */
	key: string;
	/** null — «Сейчас». Время определит сервер при создании заказа. */
	receivedAt: string | null;
	/** The client chosen among the found ones; null — a new client from the fields below. */
	clientId: number | null;
	partnerOrderNumber: string;
	/** «Новый клиент» was pressed although clients with this phone were found. */
	newClient: boolean;
	/** Храним исходное написание и выбор отдельно, чтобы отмена работала и в черновике. */
	fullName: string;
	nameCase: 'pending' | 'corrected' | 'original';
	/** Первое поле всегда есть. Помимо цифр помним выбор и ещё не завершённый ввод. */
	phones: PhoneDraft[];
	source: string;
	address: string;
	device: DeviceSelection | null;
	deviceAnchor: number | null;
	openDeviceOrder: number | null;
	/** Сотрудник ещё не выбрал конкретный ремонт. */
	needsSource: boolean;
	/** Ручной выбор гарантии другого владельца. В запрос заказа не входит. */
	confirmedSource: { clientId: number | null; deviceId: string; orderId: number } | null;
	deviceType: string;
	brand: string;
	model: string;
	color: string;
	serial: string;
	serialKind: SerialKind | null;
	password: string;
	/** The unlock pattern: the points in their order, «1596»; empty — none. */
	pattern: string;
	completeness: string[];
	condition: string[];
	checklist: Checklist | null;
	templateChange: TemplateChange | null;
	/** null — своей детали нет, пустая строка — принесли без уточнения. */
	clientPart: string | null;
	/** Выбранные подсказки сохраняются, даже если справочник поменяют до следующего открытия. */
	malfunctionChips: string[];
	malfunction: string;
	/** The master — a user marked «Мастер»; null — not chosen. */
	masterId: number | null;
	statusId: number | null;
	estimateFrom: number | null;
	estimateTo: number | null;
	prepayment: number | null;
	paymentMethod: PaymentMethod;
	paymentPointId: number | null;
	paymentTime: string;
	paymentTimeEdited: boolean;
	warranty: string;
	comment: string;
	/**
	 * What an earlier «Принять» of this key asked for (`attemptOf`) when it may have made the order: no
	 * answer came in time, or the answer came late. Until «Отмена» or another client, photos stay as they
	 * are (they would not go to that order), and an order that comes back for the key closes the sheet
	 * only if the draft is still what was asked.
	 */
	attempt: string | null;
	/**
	 * The order already accepted from this draft. Edits keep it; the sheet says so until «Отмена»,
	 * «Принять» or another client is chosen.
	 */
	acceptedAs: AcceptedMark | null;
}

/** Kept in localStorage of this device until the order is accepted or the intake cancelled. */
export const INTAKE_DRAFT_KEY = 'mw.intake.draft';

/** Минимальная длина для поиска по серийному номеру. */
const SERIAL_LOOKUP_MIN = 5;

const byOrder = (a: Status, b: Status) => a.sort_order - b.sort_order || a.id - b.id;

/** A new order starts in work: the open and diagnostics statuses that are not archived, in their order. */
export function intakeStatuses(statuses: readonly Status[]): Status[] {
	return statuses
		.filter(
			(s) => !s.archived && !s.warranty_intake && (s.kind === 'open' || s.kind === 'diagnostics')
		)
		.sort(byOrder);
}

const blankPhone = (): PhoneDraft => ({ phone: '', note: '' });

/** What the server takes as a draft and attempt key. */
const KEY_PATTERN = /^[A-Za-z0-9-]{1,64}$/;

/**
 * A UUID. `crypto.randomUUID` exists only on a secure address (https or this computer): a page opened by
 * the address of the network makes it from `getRandomValues`, which is there always.
 */
export function newDraftKey(): string {
	if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
	const b = crypto.getRandomValues(new Uint8Array(16));
	b[6] = (b[6]! & 0x0f) | 0x40;
	b[8] = (b[8]! & 0x3f) | 0x80;
	const hex = Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
	return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/** Master and warranty from the settings, the status is the first of kind «Диагностика». */
export function emptyDraft(settings: AppSettings, statuses: readonly Status[]): IntakeDraft {
	return {
		owner: null,
		key: newDraftKey(),
		receivedAt: null,
		clientId: null,
		partnerOrderNumber: '',
		newClient: false,
		fullName: '',
		nameCase: 'pending',
		phones: [blankPhone()],
		source: '',
		address: '',
		device: null,
		deviceAnchor: null,
		openDeviceOrder: null,
		needsSource: false,
		confirmedSource: null,
		deviceType: '',
		brand: '',
		model: '',
		color: '',
		serial: '',
		serialKind: null,
		password: '',
		pattern: '',
		completeness: [],
		condition: [],
		checklist: null,
		templateChange: null,
		clientPart: null,
		malfunctionChips: [],
		malfunction: '',
		masterId: settings.default_master_user_id,
		statusId: intakeStatuses(statuses).find((s) => s.kind === 'diagnostics')?.id ?? null,
		estimateFrom: null,
		estimateTo: null,
		prepayment: null,
		paymentPointId: null,
		paymentMethod: 'cash',
		paymentTime: '',
		paymentTimeEdited: false,
		warranty: settings.default_warranty,
		comment: '',
		attempt: null,
		acceptedAs: null
	};
}

// Readers of a stored record: a value of a wrong type is not there (shared with the demo of /design).

type Stored = Record<string, unknown>;

function readText(o: Stored, key: string, fallback = ''): string {
	const v = o[key];
	return typeof v === 'string' ? v : fallback;
}

function readList(o: Stored, key: string): string[] {
	const v = o[key];
	return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
}

/** Chips, also as one text (R16). */
function readChips(o: Stored, key: string): string[] {
	const v = o[key];
	return typeof v === 'string' ? splitChips(v) : readList(o, key);
}

function readMoney(o: Stored, key: string): number | null {
	const v = o[key];
	return Number.isSafeInteger(v) && (v as number) >= 0 ? (v as number) : null;
}

/** The record stored under a key, or null for nothing or garbage. */
export function readRecord(raw: string | null): Stored | null {
	let obj: unknown;
	try {
		obj = raw === null ? null : JSON.parse(raw);
	} catch {
		return null;
	}
	return typeof obj === 'object' && obj !== null && !Array.isArray(obj) ? (obj as Stored) : null;
}

const positiveId = (v: unknown) =>
	Number.isSafeInteger(v) && (v as number) > 0 ? (v as number) : null;

function savedDevice(data: Stored): DeviceSelection | null {
	const d = data.device as Partial<DeviceSelection> | null;
	if (
		!d ||
		typeof d.device_id !== 'string' ||
		!/^[a-f0-9]{32}$/.test(d.device_id) ||
		!positiveId(data.deviceAnchor) ||
		!positiveId(d.device_version) ||
		typeof d.confirm_open !== 'boolean' ||
		typeof d.warranty !== 'boolean'
	)
		return null;
	const related = positiveId(d.related_order_id);
	const version = positiveId(d.related_version);
	if (
		(d.related_order_id !== null && !related) ||
		(d.warranty && (related ? !version : data.needsSource !== true))
	)
		return null;
	return {
		device_id: d.device_id,
		device_version: d.device_version!,
		confirm_open: d.confirm_open,
		related_order_id: related,
		...(related && version ? { related_version: version } : {}),
		warranty: d.warranty
	};
}

function savedConfirmation(
	data: Stored,
	device: DeviceSelection | null
): IntakeDraft['confirmedSource'] {
	const source = data.confirmedSource as IntakeDraft['confirmedSource'];
	const clientId = positiveId(data.clientId);
	if (
		!device?.warranty ||
		!device.related_order_id ||
		source?.clientId !== clientId ||
		source.deviceId !== device.device_id ||
		source.orderId !== device.related_order_id
	)
		return null;
	return { clientId, deviceId: device.device_id, orderId: device.related_order_id };
}

/** A mark of the draft's own key, or none: a mark of 5.1 (a bare number) has no key to belong to. */
function readMark(v: unknown, key: string): AcceptedMark | null {
	if (typeof v !== 'object' || v === null) return null;
	const o = v as Stored;
	const id = positiveId(o.id);
	const clientId = positiveId(o.clientId);
	return id !== null && clientId !== null && o.key === key ? { id, key, clientId } : null;
}

function readPhones(o: Stored): PhoneDraft[] {
	const v = o.phones;
	const phones = (Array.isArray(v) ? v : []).flatMap((p: unknown) => {
		if (typeof p !== 'object' || p === null) return [];
		const { phone, note, country, entry, rejectedPaste } = p as Stored;
		if (typeof phone !== 'string') return [];
		const row: PhoneDraft = {
			phone: phoneDigits(phone),
			note: typeof note === 'string' ? note : ''
		};
		if (typeof country === 'string' && country) row.country = country;
		if (rejectedPaste === true) row.rejectedPaste = true;
		if (entry && typeof entry === 'object') {
			const { selected, text, manual } = entry as Stored;
			if (typeof text === 'string' && typeof selected === 'string') {
				row.entry = { selected, text, ...(manual === true ? { manual: true } : {}) };
			}
		}
		return [row];
	});
	return phones.length > 0 ? phones : [blankPhone()];
}

/**
 * The stored draft as `userId` may see it: another user's draft is dropped (null), one without an owner
 * (stored before owners were kept) is claimed once, one of their own stays as it is. Without a user
 * (no sign-in) nothing is checked.
 */
export function claimDraft(raw: string | null, userId: number | null): string | null {
	if (raw === null || userId === null) return raw;
	const o = readRecord(raw);
	if (o === null) return raw;
	const owner = positiveId(o.owner);
	if (owner === null) return JSON.stringify({ ...o, owner: userId });
	return owner === userId ? raw : null;
}

/** Время последней записи хранится только в браузере и не участвует в сравнении формы с отправленной. */
export function storeDraft(draft: IntakeDraft, now = Date.now()): void {
	writeStorage(INTAKE_DRAFT_KEY, JSON.stringify({ ...draft, savedAt: now }));
}

/** The draft of this device is removed: the user signed out, nobody else may see a client's data. */
export function forgetDraft(): void {
	removeStorage(INTAKE_DRAFT_KEY);
}

/** Never throws: anything missing or of a wrong type is the empty draft's value. */
export function parseDraft(
	raw: string | null,
	settings: AppSettings,
	statuses: readonly Status[]
): IntakeDraft {
	const base = emptyDraft(settings, statuses);
	const o = readRecord(raw);
	if (o === null) return base;
	const statusId = positiveId(o.statusId);
	// A draft of 5.1 has no key: it gets the new one.
	const key = typeof o.key === 'string' && KEY_PATTERN.test(o.key) ? o.key : base.key;
	const malfunctionChips = mergeSuggestions([], readChips(o, 'malfunctionChips'));
	const malfunction = readText(o, 'malfunction');
	// В старых черновиках выбранные фразы хранились отдельно от текста и шли перед ним.
	const present = selectedMalfunctions(malfunction, malfunctionChips);
	const missingChips = malfunctionChips.filter((chip) => !present.includes(chip));
	// При повторе запроса из старой версии важно отправить то же написание ФИО.
	const attempt = typeof o.attempt === 'string' ? o.attempt : null;
	const nameCase = o.nameCase ?? (attempt !== null ? 'original' : 'pending');
	const checklist = key === o.key ? readChecklist(o.checklist) : null;
	const change = o.templateChange as Partial<TemplateChange> | null;
	const source = readTemplate(change?.source);
	const receivedAt = parseLocalDateTime(readText(o, 'receivedAt'));
	const time = readText(o, 'paymentTime');
	const device = savedDevice(o);
	return {
		owner: positiveId(o.owner),
		key,
		receivedAt: receivedAt && localDateTimeValue(receivedAt) === o.receivedAt ? o.receivedAt : null,
		clientId: positiveId(o.clientId),
		partnerOrderNumber: readText(o, 'partnerOrderNumber'),
		newClient: o.newClient === true,
		fullName: readText(o, 'fullName'),
		nameCase: nameCase === 'original' || nameCase === 'corrected' ? nameCase : 'pending',
		phones: readPhones(o),
		source: readText(o, 'source'),
		address: readText(o, 'address'),
		device,
		deviceAnchor: device ? positiveId(o.deviceAnchor) : null,
		openDeviceOrder: device ? positiveId(o.openDeviceOrder) : null,
		needsSource: !!device && device.related_order_id === null && o.needsSource === true,
		confirmedSource: savedConfirmation(o, device),
		deviceType: readText(o, 'deviceType'),
		brand: readText(o, 'brand'),
		model: readText(o, 'model'),
		color: readText(o, 'color'),
		serial: readText(o, 'serial'),
		serialKind: o.serialKind === 'imei' || o.serialKind === 'sn' ? o.serialKind : null,
		password: readText(o, 'password'),
		// A pattern the server would not take (three points, a repeat) is none: it is entered again.
		pattern: isPattern(readText(o, 'pattern')) ? readText(o, 'pattern') : '',
		completeness: readChips(o, 'completeness'),
		condition: readChips(o, 'condition'),
		checklist,
		templateChange:
			source && source.id === checklist?.template.id && typeof change?.enabled === 'boolean'
				? {
						source,
						enabled: change.enabled,
						...(!change.enabled && change.deviceChanged === true ? { deviceChanged: true } : {})
					}
				: null,
		clientPart: typeof o.clientPart === 'string' ? o.clientPart : null,
		malfunctionChips,
		malfunction: missingChips.length ? joinChips([...missingChips, malfunction]) : malfunction,
		// A draft of an older version kept the master as text: it gets the default master.
		masterId: 'masterId' in o ? positiveId(o.masterId) : base.masterId,
		statusId: intakeStatuses(statuses).some((s) => s.id === statusId) ? statusId : base.statusId,
		estimateFrom: readMoney(o, 'estimateFrom'),
		estimateTo: readMoney(o, 'estimateTo'),
		prepayment: readMoney(o, 'prepayment'),
		paymentPointId: o.paymentPointId === 0 ? 0 : positiveId(o.paymentPointId),
		paymentMethod:
			o.paymentMethod === 'card' || o.paymentMethod === 'transfer' ? o.paymentMethod : 'cash',
		paymentTime: time,
		// В прежних версиях предложенное время не отличалось от введённого кассиром.
		paymentTimeEdited: o.paymentTimeEdited === true || (!('paymentTimeEdited' in o) && !!time),
		warranty: readText(o, 'warranty', base.warranty),
		comment: readText(o, 'comment'),
		attempt,
		acceptedAs: readMark(o.acceptedAs, key)
	};
}

export function suggestPaymentTime(draft: IntakeDraft, now: LocalDateTime): string {
	return formatTime(parseLocalDateTime(draft.receivedAt ?? '') ?? now);
}

/** После смены даты обновляем только предложенное время предоплаты. */
export function setReceivedAt(draft: IntakeDraft, value: string | null, now: LocalDateTime) {
	draft.receivedAt = value;
	if (!draft.paymentTimeEdited)
		draft.paymentTime = draft.prepayment ? suggestPaymentTime(draft, now) : '';
}

/** Заполнение пропуска разрешено. Замена уже указанного устройства требует нового согласия. */
export function checkTemplateDevice(
	draft: IntakeDraft,
	before: Pick<IntakeDraft, 'deviceType' | 'brand' | 'model'>
) {
	if (!draft.templateChange?.enabled) return;
	for (const key of ['deviceType', 'brand', 'model'] as const) {
		const previous = normalizeSearch(before[key]);
		if (previous && normalizeSearch(draft[key]) !== previous) {
			draft.templateChange = { ...draft.templateChange, enabled: false, deviceChanged: true };
			return;
		}
	}
}

/** До отправки сохраняем ключ копии в самом снимке. Повтор после потери ответа использует тот же ключ. */
export function prepareTemplatePublication(draft: IntakeDraft, allowed: boolean) {
	const { checklist, templateChange: change } = draft;
	if (!checklist) return;
	const device = modelDevice(draft.deviceType, draft.brand, draft.model);
	if (
		allowed &&
		device &&
		change?.enabled &&
		change.source.id === checklist.template.id &&
		!sameComposition(change.source, checklist.template) &&
		publicationMode(change.source, device) !== 'update'
	) {
		// В старой версии запрос уже мог уйти без нового поля.
		if (draft.attempt === null) checklist.published_template_id ??= newDraftKey();
	} else delete checklist.published_template_id;
}

/**
 * The answer to an order sent before the sheet was closed (or closed and opened again), about the draft
 * there is now. `close`: it is the very draft that was sent, it goes. `mark`: the same draft (its key)
 * edited since then, whatever was edited — it stays, marked as accepted. `other`: a draft begun after it.
 */
export function lateAnswer(
	now: IntakeDraft,
	sent: IntakeDraft,
	replayedOrder: Order | null
): 'close' | 'mark' | 'other' {
	// A repeat of «Принять» after no answer, of a draft changed since the first attempt: the order is
	// that of the first one, without the changes — marked, not closed.
	if (JSON.stringify(now) === JSON.stringify(sent))
		return acceptedAnswer(now, replayedOrder) === 'keep' ? 'mark' : 'close';
	return now.key === sent.key ? 'mark' : 'other';
}

/** What a «Принять» of the draft asks the server for, as text: the order without its point and photos. */
export function attemptOf(d: IntakeDraft): string {
	// Сохраняем вид попытки из прежних версий. Снимки в сравнении формы не участвуют.
	return JSON.stringify({ ...toNewOrder(d, null, true, true), attachment_draft: null });
}

/**
 * Why photos cannot be added or removed now: the order is accepted (`accepted`), or an earlier «Принять»
 * got no answer and may have made it (`unanswered`); null — they can.
 */
export function photoLock(d: IntakeDraft): 'accepted' | 'unanswered' | null {
	if (d.acceptedAs !== null) return 'accepted';
	return d.attempt !== null ? 'unanswered' : null;
}

/**
 * The photos of the draft may be the order's: it is accepted, or an attempt got no answer and its
 * `POST /orders` may still attach them. Their key is not released (deleted) when the draft goes — the
 * server's cleanup after 24 h takes what is left.
 */
export function photosMayBeOrders(d: IntakeDraft): boolean {
	return d.acceptedAs !== null || d.attempt !== null;
}

/** Повтор из другой вкладки. В заказе нет исходных полей нового клиента и текста гарантии. */
function sameAsOrder(d: IntakeDraft, order: Order): boolean {
	const form = toNewOrder(d, null, true, true);
	if ((form.serial_kind ?? null) !== (order.serial_kind ?? null)) return false;
	if ('existing' in form.client && form.client.existing !== order.client_id) return false;
	if (form.status_id !== null && form.status_id !== order.status_id) return false;
	if ((form.partner_order_number ?? '').trim() !== (order.partner_order_number ?? '').trim())
		return false;
	// Пустая строка означает, что клиент принёс деталь без уточнения.
	if (form.client_part?.trim() !== order.client_part?.trim()) return false;
	for (const key of [
		'device_type',
		'brand',
		'model',
		'serial',
		'color',
		'device_password',
		'device_pattern',
		'completeness',
		'device_condition',
		'malfunction',
		'internal_comment'
	] as const) {
		if (form[key].trim() !== order[key]?.trim()) return false;
	}
	for (const key of ['master_user_id', 'estimate_from', 'estimate_to', 'prepayment'] as const) {
		if (form[key] !== order[key]) return false;
	}
	if (form.checklist?.note.trim() !== order.checklist?.note.trim()) return false;
	const results = form.checklist?.results ?? [];
	const saved = order.checklist?.results ?? [];
	return (
		results.length === saved.length &&
		results.every((item, i) => {
			const other = saved[i];
			return (
				other?.key === item.key &&
				other.status === item.status &&
				other.note.trim() === item.note.trim()
			);
		})
	);
}

/** При выборе в форме related_version добавлялся после warranty, при чтении черновика — до него. */
function normalizeSourceAttempt(attempt: string): string {
	const order = readRecord(attempt);
	const device = order?.device;
	if (!order || !device || typeof device !== 'object' || !('related_version' in device))
		return attempt;
	const { related_version, ...rest } = device;
	return JSON.stringify({ ...order, device: { ...rest, related_version } });
}

/**
 * «Принять» got its order back. `close`: the order is the draft as it is. `keep`: the order was made by
 * an earlier attempt of this key and the draft was changed since, so the changes are not in it — the
 * sheet stays and says so.
 */
export function acceptedAnswer(d: IntakeDraft, replayedOrder: Order | null): 'close' | 'keep' {
	// После обрыва связи первая попытка могла не дойти до сервера.
	if (replayedOrder === null) return 'close';
	// После нескольких обрывов заказ мог создать любой из повторов, а в черновике остался первый.
	// В режиме «Сейчас» сервер ставит время создания, даже если ответ пришёл на другой день.
	if ((d.receivedAt ?? replayedOrder.created_at) !== replayedOrder.received_at) return 'keep';
	if (d.attempt === null) return sameAsOrder(d, replayedOrder) ? 'close' : 'keep';
	const current = attemptOf(d);
	if (d.attempt === current) return 'close';
	return d.device?.related_version &&
		normalizeSourceAttempt(d.attempt) === normalizeSourceAttempt(current)
		? 'close'
		: 'keep';
}

/** The client an attempt was sent for: an existing one or the fields of a new one. */
function attemptClient(attempt: string): ClientRef | null {
	try {
		return (JSON.parse(attempt) as NewOrder).client;
	} catch {
		return null;
	}
}

/**
 * После потери ответа выбранную карточку мог создать сервер при первом приёме. Совпадение телефона
 * или полного ФИО при отсутствии номеров у обеих сторон сохраняет ключ для повтора.
 */
export function startsAnotherOrder(
	d: IntakeDraft,
	client: Pick<Client, 'id' | 'full_name' | 'phones'>
): boolean {
	if (d.acceptedAs !== null) return d.acceptedAs.clientId !== client.id;
	if (d.attempt === null) return false;
	const sent = attemptClient(d.attempt);
	if (sent === null) return true;
	if ('existing' in sent) return sent.existing !== client.id;
	const keys = sent.new.phones.map((p) => phoneKey(p.phone, p.country)).filter((k) => k !== '');
	if (keys.length === 0 && client.phones.length === 0) {
		const name = normalizeSearch(sent.new.full_name);
		return name === '' || name !== normalizeSearch(client.full_name);
	}
	return !client.phones.some((p) => keys.includes(phoneKey(p.phone, p.country)));
}

/** Заполняем только идентификационные данные. Пароль, осмотр, жалоба и деньги относятся к приёму. */
export function applyDevice(d: IntakeDraft, device: DeviceSummary) {
	d.device = {
		device_id: device.id,
		device_version: device.version,
		confirm_open: false,
		related_order_id: null,
		warranty: false
	};
	d.deviceAnchor = device.anchor_id;
	d.openDeviceOrder = device.open_order_id;
	d.needsSource = false;
	d.confirmedSource = null;
	d.deviceType = device.device_type;
	d.brand = device.brand;
	d.model = device.model;
	d.color = device.color;
	d.serial = device.serial;
	d.serialKind = device.serial_kind ?? null;
}

export function unlinkDevice(d: IntakeDraft) {
	d.device = null;
	d.deviceAnchor = null;
	d.openDeviceOrder = null;
	d.needsSource = false;
	d.confirmedSource = null;
}

/**
 * Intake for a client (from the client's card): their draft stays, a draft of anyone else is replaced,
 * and so is a draft already accepted.
 */
export function withPrefill(
	d: IntakeDraft,
	prefill: IntakePrefill,
	settings: AppSettings,
	statuses: readonly Status[],
	storedKey: string | null = null
): IntakeDraft {
	const id = prefill.clientId;
	if (prefill.device) {
		const fresh = emptyDraft(settings, statuses);
		// Даже у пустой сохранённой формы по ключу могут быть фото или незавершённая загрузка.
		if (
			!d.acceptedAs &&
			(d.key === storedKey ||
				(d.clientId !== null && d.clientId !== id) ||
				JSON.stringify({ ...d, owner: null, key: fresh.key, clientId: null }) !==
					JSON.stringify(fresh))
		)
			return d;
		const next = { ...fresh, clientId: id ?? null };
		applyDevice(next, prefill.device);
		return next;
	}
	if (id === undefined || (d.clientId === id && d.acceptedAs === null)) return d;
	return { ...emptyDraft(settings, statuses), clientId: id };
}

// Chips of «Комплектность» and «Внешнее состояние» are one text in the order (R16).

export function joinChips(chips: readonly string[]): string {
	return chips
		.map((c) => c.trim())
		.filter(Boolean)
		.join(', ');
}

export function splitChips(text: string): string[] {
	return text
		.split(',')
		.map((c) => c.trim())
		.filter(Boolean);
}

/** split сохраняет разделители на нечётных позициях. Запятая в конце строки — часть её переноса. */
const MALFUNCTION_SEPARATOR = /(,[ \t]*(?:\r\n|[\r\n])?|\r\n|[\r\n])/;

function malfunctionMatches(parts: readonly string[], phrase: string) {
	const key = normalizeSearch(phrase);
	// Многострочное название из старого справочника может занимать несколько частей.
	const width = phrase.split(MALFUNCTION_SEPARATOR).length;
	const matches: { start: number; width: number }[] = [];
	for (let i = 0; i + width <= parts.length; i += 2) {
		if (normalizeSearch(parts.slice(i, i + width).join('')) === key) {
			matches.push({ start: i, width });
			i += width - 1;
		}
	}
	return matches;
}

export function selectedMalfunctions(text: string, options: readonly string[]): string[] {
	const parts = text.split(MALFUNCTION_SEPARATOR);
	return options.filter((phrase) => malfunctionMatches(parts, phrase).length > 0);
}

export function updateMalfunctionChips(
	text: string,
	before: readonly string[],
	after: readonly string[]
): string {
	for (const phrase of before.filter((value) => !after.includes(value))) {
		const parts = text.split(MALFUNCTION_SEPARATOR);
		// Справа налево, чтобы индексы оставшихся совпадений не сдвигались.
		for (const { start, width } of malfunctionMatches(parts, phrase).reverse()) {
			// Между соседними фразами оставляем один разделитель. Перевод строки важнее запятой.
			const left = parts[start - 1];
			const removeLeft =
				left !== undefined && (start + width === parts.length || !/[\r\n]/.test(left));
			parts.splice(removeLeft ? start - 1 : start, width + 1);
		}
		text = parts.join('');
	}
	for (const phrase of after.filter((value) => !before.includes(value))) {
		if (selectedMalfunctions(text, [phrase]).length > 0) continue;
		if (!text.trim()) text = phrase;
		else if (text.endsWith(',')) text += ' ' + phrase;
		else if (/[,\r\n][ \t]*$/.test(text)) text += phrase;
		else text += ', ' + phrase;
	}
	return text;
}

export type RequiredKey = 'contact' | 'deviceType' | 'brand' | 'model' | 'malfunction';
export const REQUIRED_LABELS: Record<RequiredKey, string> = {
	contact: 'Телефон или ФИО',
	deviceType: 'Тип устройства',
	brand: 'Бренд',
	model: 'Модель',
	malfunction: 'Неисправность'
};

/** A phone counts from five digits: a small town number «2-12-34» is one too. */
const MIN_PHONE_DIGITS = 5;

function phoneError(row: PhoneDraft, defaultCountry: string | undefined): string | undefined {
	if (row.rejectedPaste) return ru.phoneCountry.errors.multiple;
	if (!defaultCountry && (row.country || row.entry?.text)) return ru.phoneCountry.errors.server;
	if (!row.entry) return;
	const result = analysePhone(row.entry);
	if (result.error) return ru.phoneCountry.errors[result.error];
	if (result.phone !== row.phone || (row.phone && result.country !== row.country)) {
		return ru.phoneCountry.errors.code;
	}
}

// Достаточно одного пригодного номера. Ошибки остальных проверяем отдельно перед отправкой.
function isContactPhone(row: PhoneDraft, defaultCountry: string | undefined): boolean {
	return phoneDigits(row.phone).length >= MIN_PHONE_DIGITS && !phoneError(row, defaultCountry);
}

/** Неполный номер нельзя отправить как местный даже при заполненном ФИО. */
export function phoneIssue(d: IntakeDraft, defaultCountry: string | undefined) {
	if (d.clientId !== null) return;
	for (const [index, row] of d.phones.entries()) {
		const message = phoneError(row, defaultCountry);
		if (message) return { index, message };
	}
}

/**
 * Spec 6.5: a phone or a name (or a found client), the device type and the malfunction.
 * `strict` is the setting «intake_required_fields»: then the server also wants the brand and the model.
 * In the order of the form.
 */
export function missingRequired(
	d: IntakeDraft,
	strict = false,
	defaultCountry?: string
): RequiredKey[] {
	const missing: RequiredKey[] = [];
	const blank = (v: string) => v.trim() === '';
	if (
		d.clientId === null &&
		blank(d.fullName) &&
		!d.phones.some((row) => isContactPhone(row, defaultCountry))
	)
		missing.push('contact');
	if (blank(d.deviceType)) missing.push('deviceType');
	if (strict && blank(d.brand)) missing.push('brand');
	if (strict && blank(d.model)) missing.push('model');
	if (blank(d.malfunction)) missing.push('malfunction');
	return missing;
}

/** При отправке прямо из поля событие потери фокуса может ещё не произойти. */
export function newClientName(d: IntakeDraft): string {
	return d.nameCase === 'original' ? d.fullName : correctPersonalName(d.fullName);
}

export function finishClientName(d: IntakeDraft): boolean {
	if (d.clientId !== null || d.nameCase !== 'pending' || newClientName(d) === d.fullName)
		return false;
	d.nameCase = 'corrected';
	return true;
}

/**
 * The order the draft becomes; text trimmed (except the password), money in kopecks. The key of the
 * draft is the key of the attempt, and the photos of the draft go with it when it has any.
 */
export function toNewOrder(
	d: IntakeDraft,
	pointId: number | null,
	cashSupported = false,
	serialKindSupported = false
): NewOrder {
	const partnerNumber = d.partnerOrderNumber.trim();
	const serial = d.serial.trim();
	const phones = d.phones.map(clientPhone).filter((p) => p.phone !== '' || p.note !== '');
	return {
		client:
			d.clientId !== null
				? { existing: d.clientId }
				: {
						new: {
							full_name: newClientName(d).trim(),
							phones,
							address: d.address.trim(),
							note: '',
							source: d.source.trim(),
							blacklisted: false
						}
					},
		service_point_id: pointId,
		...(partnerNumber ? { partner_order_number: partnerNumber } : {}),
		...(d.receivedAt ? { received_at: d.receivedAt } : {}),
		...(d.device ? { device: d.device } : {}),
		status_id: d.device?.warranty ? null : d.statusId,
		device_type: d.deviceType.trim(),
		brand: d.brand.trim(),
		model: d.model.trim(),
		serial,
		...(serialKindSupported && serial && d.serialKind ? { serial_kind: d.serialKind } : {}),
		color: d.color.trim(),
		device_password: d.password,
		device_pattern: d.pattern,
		completeness: joinChips(d.completeness),
		device_condition: joinChips(d.condition),
		client_part: d.clientPart,
		malfunction: d.malfunction.trim(),
		internal_comment: d.comment.trim(),
		master_user_id: d.masterId,
		estimate_from: d.estimateFrom,
		estimate_to: d.estimateTo,
		prepayment: d.prepayment ?? 0,
		...(d.prepayment
			? {
					payment_method: d.paymentMethod,
					payment_time: paymentTime(d.paymentTime),
					...paymentPoint(cashSupported, d.paymentPointId)
				}
			: {}),
		warranty: d.device?.warranty ? '' : d.warranty.trim(),
		need_call: false,
		need_parts: false,
		// Последний снимок с телефона уже может быть на сервере, пока уведомление ещё в пути.
		...(d.checklist ? { checklist: d.checklist } : {}),
		attachment_draft: d.key,
		request_key: d.key
	};
}

/** Suggestions of a field: the dictionary in its order, then values of past orders not in it. */
export function mergeSuggestions(
	dictionary: readonly string[],
	values: readonly string[]
): string[] {
	const seen = new Set<string>();
	const out: string[] = [];
	for (const v of [...dictionary, ...values]) {
		const text = v.trim();
		const key = normalizeSearch(text);
		if (key === '' || seen.has(key)) continue;
		seen.add(key);
		out.push(text);
	}
	return out;
}

// The right column.

/** The serial to look past orders up by, from five characters. */
export function serialQuery(serial: string): string | null {
	const text = serial.trim();
	return text.length >= SERIAL_LOOKUP_MIN ? text : null;
}
