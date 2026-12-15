export interface LocalDateTime {
	year: number;
	month: number;
	day: number;
	hour: number;
	minute: number;
	second: number;
}

const SHORT_MONTHS = [
	'янв',
	'фев',
	'мар',
	'апр',
	'мая',
	'июн',
	'июл',
	'авг',
	'сен',
	'окт',
	'ноя',
	'дек'
];
const FULL_MONTHS = [
	'января',
	'февраля',
	'марта',
	'апреля',
	'мая',
	'июня',
	'июля',
	'августа',
	'сентября',
	'октября',
	'ноября',
	'декабря'
];

export function daysInMonth(year: number, month: number): number {
	return new Date(Date.UTC(year, month, 0)).getUTCDate();
}

const RE = /^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2})(?:\.\d+)?)?)?$/;

export function parseLocalDateTime(value: string): LocalDateTime | null {
	const m = RE.exec(value.trim());
	if (!m) return null;
	const [year, month, day, hour, minute, second] = [m[1], m[2], m[3], m[4], m[5], m[6]].map((x) =>
		x === undefined ? 0 : Number(x)
	) as [number, number, number, number, number, number];
	if (month < 1 || month > 12 || day < 1 || day > daysInMonth(year, month)) return null;
	if (hour > 23 || minute > 59 || second > 59) return null;
	return { year, month, day, hour, minute, second };
}

export function nowLocal(): LocalDateTime {
	const d = new Date();
	return {
		year: d.getFullYear(),
		month: d.getMonth() + 1,
		day: d.getDate(),
		hour: d.getHours(),
		minute: d.getMinutes(),
		second: d.getSeconds()
	};
}

const p2 = (n: number) => String(n).padStart(2, '0');
export const formatTime = (t: LocalDateTime) => `${p2(t.hour)}:${p2(t.minute)}`;
/** Day number for differences in calendar days; the time of day is ignored. */
export const dayNumber = (t: LocalDateTime) => Date.UTC(t.year, t.month - 1, t.day) / 86_400_000;

function dotted(t: LocalDateTime): string {
	return `${p2(t.day)}.${p2(t.month)}.${t.year}`;
}

export function formatRelative(value: string, now: LocalDateTime): string {
	const t = parseLocalDateTime(value);
	if (!t) return value;
	const diff = dayNumber(now) - dayNumber(t);
	if (diff === 0) return `сегодня ${formatTime(t)}`;
	if (diff === 1) return `вчера ${formatTime(t)}`;
	if (t.year !== now.year) return dotted(t);
	return `${t.day} ${SHORT_MONTHS[t.month - 1]} ${formatTime(t)}`;
}

function fullDateTime(t: LocalDateTime): string {
	return `${t.day} ${FULL_MONTHS[t.month - 1]} ${t.year}, ${formatTime(t)}`;
}

export function formatFull(value: string): string {
	const t = parseLocalDateTime(value);
	return t ? fullDateTime(t) : value;
}

/** «07.03.2026» of a moment already parsed (one computed here, such as the end of a warranty). */
export function formatDay(t: LocalDateTime): string {
	return dotted(t);
}

export function formatDate(value: string): string {
	const t = parseLocalDateTime(value);
	return t ? dotted(t) : value;
}

/* В истории ставок и в выдаче важна и секунда перехода. */
export function formatPrecise(value: string): string {
	const t = parseLocalDateTime(value);
	if (!t) return value;
	return fullDateTime(t) + (t.second ? `:${p2(t.second)}` : '');
}

/** Local calendar range with the common month and year printed once. */
export function formatDateRange(from: string, to: string): string {
	const first = parseLocalDateTime(from);
	const last = parseLocalDateTime(to);
	if (!first || !last) return `${from} – ${to}`;
	const end = `${last.day} ${FULL_MONTHS[last.month - 1]} ${last.year}`;
	if (first.year === last.year && first.month === last.month) {
		return first.day === last.day ? end : `${first.day}–${end}`;
	}
	const start = `${first.day} ${FULL_MONTHS[first.month - 1]}`;
	return `${first.year === last.year ? start : `${start} ${first.year}`} – ${end}`;
}

/** «2026-03-07» of a moment: the day as a date field and the server write it. */
export function isoDay(t: LocalDateTime): string {
	return `${t.year}-${p2(t.month)}-${p2(t.day)}`;
}

/** Местная дата и время предприятия с точностью до секунды, без смещения. */
export function localDateTimeValue(value: LocalDateTime): string {
	return `${isoDay(value)}T${formatTime(value)}:${p2(value.second)}`;
}

/** The first moment of a day «2026-03-07», as the server takes a local time. */
export const startOfDay = (day: string): string => `${day}T00:00:00`;

/** «25.11» of a day «2026-11-25»: a label of a chart by days. */
export function formatDayMonth(value: string): string {
	const t = parseLocalDateTime(value);
	return t ? `${p2(t.day)}.${p2(t.month)}` : value;
}

/** «ноя 2026» of any day of the month: a label of a chart by months. */
export function formatMonthYear(value: string): string {
	const t = parseLocalDateTime(value);
	return t ? `${SHORT_MONTHS[t.month - 1]} ${t.year}` : value;
}

/** Время с точностью до минуты. На цифровой клавиатуре можно набрать четыре цифры подряд. */
export function readTime(text: string): string | null {
	const withColon = text.replace(/^(\d{2})(\d{2})$/, '$1:$2');
	const match = /^(\d{1,2}):(\d{2})$/.exec(withColon);
	if (!match || Number(match[1]) > 23 || Number(match[2]) > 59) return null;
	return match[1]!.padStart(2, '0') + ':' + match[2];
}

/** Время платежа по местным часам предприятия. */
export function paymentTime(text: string): string | undefined {
	const clock = readTime(text);
	return clock ? clock + ':00' : undefined;
}

export function formatPaymentTime(text: string): string {
	return readTime(text.slice(0, 5)) ?? '';
}

/** Исправление календарного дня заказа сохраняет часы, минуты и секунды предприятия. */
export function replaceDay(moment: string | null, day: string): string {
	const t = moment && parseLocalDateTime(moment);
	return t ? `${day}T${formatTime(t)}:${p2(t.second)}` : startOfDay(day);
}
