import { onSessionReset } from '#lib/app/session-reset.js';
import { ru } from '#lib/i18n/ru.js';

const t = ru.support;
type Events = typeof t.events;
export type SupportEvent = { [K in keyof Events]: keyof Events[K] }[keyof Events];
export type SupportSection = keyof typeof t.sections;
export type SupportPeriod = keyof typeof t.periods;

const limit = 300;
const day = 24 * 60 * 60_000;
const recent = 15 * 60_000;

// События выбираем только по точному совпадению с закрытым словарём.
// Ни аргументов команд, ни тел запросов, ни строк ошибок в буфере нет.
const dictionary = new Map<string, { section: keyof Events; message: string }>();
for (const section of Object.keys(t.events) as (keyof Events)[]) {
	for (const [key, message] of Object.entries(t.events[section])) {
		dictionary.set(key, { section, message });
	}
}

interface Entry {
	at: number;
	section: keyof Events;
	message: string;
}

const entries: Entry[] = [];
let generation = 0;
const resets = new Set<() => void>();

export function onSupportReset(reset: () => void) {
	resets.add(reset);
	return () => void resets.delete(reset);
}

export function resetSupport() {
	generation++;
	entries.length = 0;
	for (const reset of resets) reset();
}
onSessionReset(resetSupport);

function prune(now: number) {
	while (entries.length && entries[0]!.at < now - day) entries.shift();
}

function append(event: SupportEvent, elapsed?: number, status?: number) {
	const definition = dictionary.get(event);
	if (!definition) return;
	let { message } = definition;
	if (status === 0) message += ' · ' + t.noResponse;
	else if (status !== undefined && Number.isInteger(status) && status >= 100 && status <= 599)
		message += ' · HTTP ' + status;
	if (elapsed !== undefined) message += ' · ' + Math.round(elapsed) + ' ' + t.ms;
	push(definition.section, message);
}

function push(section: keyof Events, message: string) {
	if (typeof window === 'undefined') return;
	const at = Date.now();
	prune(at);
	if (entries.length === limit) entries.shift();
	entries.push({ at, section, message });
}

/** Уточняем, с каким портом возникла проблема. Адрес и содержимое QR в буфер не попадают. */
export function recordPhoneRoute(login: boolean, origin: string) {
	let url: URL;
	try {
		url = new URL(origin);
	} catch {
		return;
	}
	if (url.origin !== origin || (url.protocol !== 'http:' && url.protocol !== 'https:')) return;
	const secure = url.protocol === 'https:';
	const port = url.port ? Number(url.port) : secure ? 443 : 80;
	if (Number.isInteger(port) && port > 0 && port <= 65535)
		push('phone', t.phoneRoute(login, secure, port));
}

export function recordSupport(event: SupportEvent): void {
	append(event);
}

/** Вызвать до первого await. Ответ, пришедший после выхода, не попадёт в новый сеанс. */
export function beginSupport() {
	const epoch = generation;
	const start = performance.now();
	return (event: SupportEvent, status?: number) => {
		if (epoch === generation) append(event, performance.now() - start, status);
	};
}

const dateTime = new Intl.DateTimeFormat('ru-RU', {
	year: 'numeric',
	month: '2-digit',
	day: '2-digit',
	hour: '2-digit',
	minute: '2-digit',
	second: '2-digit'
});

function fileName(at: number) {
	const d = new Date(at);
	const two = (n: number) => String(n).padStart(2, '0');
	const date = [d.getFullYear(), two(d.getMonth() + 1), two(d.getDate())].join('-');
	return 'MyWork-' + date + '-' + two(d.getHours()) + two(d.getMinutes()) + '.txt';
}

/** В предпросмотр, файл и буфер обмена идёт один снимок журнала. */
export function supportReport(
	section: SupportSection = 'all',
	period: SupportPeriod = 'recent',
	version?: string
) {
	const at = Date.now();
	prune(at);
	const lines: string[] = [t.header, t.deviceTime + ' — ' + dateTime.format(at)];
	if (
		typeof version === 'string' &&
		/^\d{1,4}\.\d{1,4}\.\d{1,4}(-(alpha|beta|rc)\.\d{1,4})?$/.test(version)
	)
		lines.push(t.server + ' — ' + version);
	lines.push(t.sections[section] + ' · ' + t.periods[period], '');
	const selected = entries.filter(
		(entry) =>
			(section === 'all' || section === entry.section) &&
			(period === 'session' || at - entry.at <= recent)
	);
	if (!selected.length) lines.push(t.empty);
	for (const entry of selected) {
		lines.push([dateTime.format(entry.at), t.sections[entry.section], entry.message].join(' · '));
	}
	return { name: fileName(at), text: lines.join('\n') };
}
