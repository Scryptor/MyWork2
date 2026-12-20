import { onSessionReset } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';
import { causeText } from './cause.js';
import { problemFor, summary } from './summary.js';

const t = ru.support;
type Events = typeof t.events;
export type SupportEvent = { [K in keyof Events]: keyof Events[K] }[keyof Events];
export type SupportSection = keyof typeof t.sections;
export type SupportPeriod = keyof typeof t.periods;
type Section = Exclude<SupportSection, 'all'>;
export interface Entry {
	id: string;
	at: number;
	section: Section;
	message: string;
	failed: boolean;
	operation: string;
	requestId?: string;
	run?: string;
	previousOperation?: string;
	recoveredBy?: string;
	commandResult?: {
		trace: string;
		action: string;
		ok: boolean;
		error?: string | null;
		issue?: Attempt['cause'];
	};
	succeeded?: boolean;
	httpsResult?: boolean;
	httpsContext?: Omit<Attempt, 'operation'> & { action: string };
}
export interface Snapshot {
	nativeRun?: string;
	entries: Entry[];
	notices: string[];
	at: number;
}
const day = 86400000;
export function supportId() {
	return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) =>
		b.toString(16).padStart(2, '0')
	).join('');
}
const run = supportId();
const dictionary = new Map<string, { section: keyof Events; message: string }>();
for (const section of Object.keys(t.events) as (keyof Events)[]) {
	for (const [key, message] of Object.entries(t.events[section]))
		dictionary.set(key, { section, message });
}
let entries: Entry[] = [];
let generation = 0;
let database: string | null = null;
let restored: Entry[] = [];
let sequence = 0;
let lastScopeRequest = 0;
export function supportDatabase() {
	return database;
}
let skipped = 0;
let bytes = 0;
function sizeOf(entry: Entry) {
	return 512 + entry.message.length * 3;
}
let storageError = false;
let profileUnavailable = false;
let persist: ((entry: Entry) => void) | undefined;
const resets = new Set<() => void>();
export function onSupportReset(reset: () => void) {
	resets.add(reset);
	return () => void resets.delete(reset);
}
export function resetSupport() {
	generation++;
	restored = [];
	database = null;
	entries = [];
	bytes = 0;
	skipped = 0;
	storageError = false;
	profileUnavailable = false;
	for (const reset of resets) reset();
}
onSessionReset(resetSupport);
export function currentSupport() {
	const epoch = generation;
	return () => epoch === generation;
}
function validDatabase(value: unknown): value is string {
	return typeof value === 'string' && /^[a-f0-9]{32}$/.test(value);
}
export function connectJournal(restore: Entry[], save: (entry: Entry) => void, scope?: unknown) {
	persist = save;
	restored = restore;
	if (validDatabase(scope)) database = scope;
}

/** Для перезаписи архива. До сверки базы восстановленные события скрыты в snapshot(). */
export function storedEntries(): Entry[] {
	return [...restored, ...entries];
}

/** Отложенная история видна после сверки базы. При обрыве связи и на старом
 * сервере остаёмся в том же сеансе. Поздний ответ не переключает базу назад. */
export function beginSupportRequest() {
	const number = ++sequence;
	let current = currentSupport();
	return (headers?: Headers) => {
		if (!current()) return false;
		const scope = headers?.get('X-MW-Support-Scope');
		if (validDatabase(scope)) {
			if (database !== scope && number < lastScopeRequest) return false;
			if (database !== scope && (database !== null || restored.length)) {
				resetSupport();
				current = currentSupport();
			}
			database = scope;
			lastScopeRequest = Math.max(lastScopeRequest, number);
		}
		if (restored.length) {
			entries = [...restored, ...entries];
			restored = [];
			bytes = entries.reduce((sum, e) => sum + sizeOf(e), 0);
			prune(Date.now());
		}
		return true;
	};
}
export function storageFailed(reason?: unknown) {
	if (reason === 'profile_unavailable') profileUnavailable = true;
	else storageError = true;
}
function prune(now: number) {
	while (entries.length && entries[0]!.at < now - 7 * day) bytes -= sizeOf(entries.shift()!);
	while (entries.length > 2000 || bytes > 20 * 1024 * 1024) {
		const index = entries.findIndex((e) => !e.failed && e.section === 'api');
		bytes -= sizeOf(entries.splice(Math.max(0, index), 1)[0]!);
		skipped++;
	}
}
export function snapshot(): Snapshot {
	const at = Date.now();
	prune(at);
	const notices = [];
	if (skipped) notices.push('Пропущено событий · ' + skipped);
	if (profileUnavailable) notices.push(t.profileUnavailable);
	if (storageError)
		notices.push('Хранилище журнала недоступно или заполнено. История может быть неполной.');
	return { entries: [...entries], notices, at };
}

export function trace(
	section: Section,
	message: string,
	failed = false,
	operation = supportId(),
	requestId?: string,
	poll = false
) {
	if (typeof window === 'undefined') return;
	const at = Date.now();
	const entry: Entry = {
		id: supportId(),
		run,
		at,
		section,
		message,
		failed,
		operation,
		requestId
	};
	const last = entries.at(-1);
	if (
		poll &&
		!failed &&
		last &&
		!last.failed &&
		last.run === run &&
		last.section === section &&
		(section !== 'vps' || last.operation === operation) &&
		last.message.split(' · длительность')[0] === entry.message.split(' · длительность')[0]
	) {
		const times = Number(/ ×(\d+) /.exec(last.message)?.[1] ?? 1) + 1;
		const first = /начало (.+)$/.exec(last.message)?.[1] ?? stamp(last.at);
		entry.message += ' ×' + times + ' · начало ' + first;
		entry.id = last.id;
		entries.pop();
		bytes -= sizeOf(last);
	}
	entries.push(entry);
	bytes += sizeOf(entry);
	prune(at);
	try {
		persist?.(entry);
	} catch {
		storageFailed();
	}
}

export function beginFailure(action: string, section: Section = 'app') {
	const current = currentSupport();
	return (error: unknown) => {
		if (
			current() &&
			!((error instanceof Error || error instanceof DOMException) && error.name === 'AbortError')
		)
			trace(section, action + ' · ' + causeText(error), true, operationOf(error));
	};
}
export function eventLabel(event: SupportEvent) {
	return dictionary.get(event);
}
export function recordPhoneRoute(login: boolean, origin: string) {
	try {
		const url = new URL(origin);
		if (url.origin !== origin || !['http:', 'https:'].includes(url.protocol)) return;
		const secure = url.protocol === 'https:';
		const port = url.port ? Number(url.port) : secure ? 443 : 80;
		if (port > 0) trace('phone', t.phoneRoute(login, secure, port) + ' · ' + origin);
	} catch {
		return;
	}
}
export function recordSupport(event: SupportEvent) {
	beginSupport()(event);
}
const operations = new WeakMap<object, string>();
export function operationOf(value: unknown) {
	return value && typeof value === 'object' ? operations.get(value) : undefined;
}
export function withOperation<T extends object>(value: T, id?: string) {
	if (id) operations.set(value, id);
	return value;
}
export function beginSupport() {
	const current = currentSupport();
	const start = performance.now();
	const operation = supportId();
	return (event: SupportEvent, status?: number, related?: unknown) => {
		const def = dictionary.get(event);
		if (!current() || !def) return;
		let message = def.message;
		if (status === 0) message += ' · ' + t.noResponse;
		else if (typeof status === 'number' && Number.isInteger(status)) message += ' · HTTP ' + status;
		trace(
			def.section,
			message + ' · ' + Math.round(performance.now() - start) + ' ' + t.ms,
			event === 'portsSuggested' ||
				/(Failed|Error|Issue|Missing|Changed|Warning)$/.test(event) ||
				status === 0 ||
				Number(status) >= 400,
			(typeof related === 'object' && related !== null && operations.get(related)) || operation
		);
	};
}

const two = (n: number) => String(n).padStart(2, '0');
function stamp(at: number) {
	const d = new Date(at);
	const offset = -d.getTimezoneOffset();
	return (
		[d.getFullYear(), two(d.getMonth() + 1), two(d.getDate())].join('-') +
		' ' +
		[two(d.getHours()), two(d.getMinutes()), two(d.getSeconds())].join(':') +
		'.' +
		String(d.getMilliseconds()).padStart(3, '0') +
		' ' +
		(offset >= 0 ? '+' : '-') +
		two(Math.floor(Math.abs(offset) / 60)) +
		':' +
		two(Math.abs(offset) % 60)
	);
}
export function problems(data: Snapshot, section: SupportSection) {
	return data.entries
		.filter((e) => e.failed && (section === 'all' || e.section === section))
		.reverse();
}
export interface Attempt {
	operation: string;
	previous?: string | null;
	cause?: {
		source: string;
		stage: string;
		code: string;
		resource?: string;
		expected?: string | null;
		actual?: string | null;
	} | null;
}

export function primaryProblem(data: Snapshot, attempt: Attempt) {
	return problemFor(
		data.entries.filter((e) => e.operation === attempt.operation),
		attempt.cause
	);
}

export function reportEntries(
	section: SupportSection,
	period: SupportPeriod,
	data: Snapshot,
	issue?: string,
	attempt?: Attempt
) {
	const { at } = data;
	const pinned = period === 'failure' ? attempt : undefined;
	const latest = pinned
		? primaryProblem(data, pinned)
		: problems(data, section).find((e) => !issue || e.id === issue);
	const selected = data.entries.filter((e) => {
		if (period === 'failure') return e.operation === (pinned?.operation ?? latest?.operation);
		if (section !== 'all' && e.section !== section) return false;
		if (period === 'session')
			return e.run === run || (!!data.nativeRun && e.run === data.nativeRun);
		return at - e.at <= (period === 'recent' ? 900000 : period === 'day' ? day : 7 * day);
	});
	return { pinned, latest, selected };
}
export function supportReport(
	section: SupportSection = 'all',
	period: SupportPeriod = 'history',
	version?: string,
	data = snapshot(),
	issue?: string,
	details?: Map<string, string[]>,
	attempt?: Attempt
) {
	const { at, notices } = data;
	const { pinned, latest, selected } = reportEntries(section, period, data, issue, attempt);
	const lines = [t.header, t.privacy, t.deviceTime + ' — ' + stamp(at)];
	if (
		typeof version === 'string' &&
		/^\d{1,4}\.\d{1,4}\.\d{1,4}(-(alpha|beta|rc)\.\d{1,4})?$/.test(version)
	)
		lines.push(t.server + ' — ' + version);
	for (const line of summary(selected, stamp, attempt, period === 'failure', latest, data.entries))
		lines.push(line);
	lines.push(
		...notices,
		t.sections[section] + ' · ' + (pinned ? t.attempt : t.periods[period]),
		''
	);
	if (!selected.length) lines.push(t.empty);
	for (const e of selected) {
		lines.push(
			[
				stamp(e.at),
				e.operation,
				e.requestId && e.requestId !== e.operation ? 'запрос ' + e.requestId : '',
				t.sections[e.section],
				e.failed ? 'Ошибка' : '',
				e.message
			]
				.filter(Boolean)
				.join(' · ')
		);
		if (e.requestId) lines.push(...(details?.get(e.requestId) ?? []));
	}
	return {
		name: 'MyWork-' + stamp(at).slice(0, 16).replace(' ', '-').replace(':', '') + '.txt',
		// Поле просмотра HTML использует LF. Копия и файл берут тот же
		// снимок текста, исходные сообщения в архиве остаются без изменений.
		text: lines.join('\n').replace(/\r\n?/g, '\n'),
		selected
	};
}
