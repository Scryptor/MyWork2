import { CalendarDateTime, fromAbsolute, toCalendarDate } from '@internationalized/date';
import { parseLocalDateTime, nowLocal, type LocalDateTime } from '#lib/format/date.js';

/** Moment as a number of milliseconds that behaves like a UTC clock for local-time fields. */
const asMillis = (t: LocalDateTime) =>
	Date.UTC(t.year, t.month - 1, t.day, t.hour, t.minute, t.second);

function fromMillis(ms: number): LocalDateTime {
	const d = new Date(ms);
	return {
		year: d.getUTCFullYear(),
		month: d.getUTCMonth() + 1,
		day: d.getUTCDate(),
		hour: d.getUTCHours(),
		minute: d.getUTCMinutes(),
		second: d.getUTCSeconds()
	};
}

class ServerClock {
	/** Server time minus `Date.now()` at the moment of the last sync; null before the first sync. */
	offset = $state<number | null>(null);

	/** Момент на сервере и зона мастерской позволяют учесть перевод часов между синхронизациями. */
	#utcOffset = $state<number | null>(null);
	#timeZone = $state<string | null>(null);

	sync(
		serverTime: string,
		timeZone?: string,
		receivedAt = Date.now(),
		httpDate?: string | null
	): void {
		const t = parseLocalDateTime(serverTime);
		if (!t) return;
		this.offset = asMillis(t) - receivedAt;
		this.#utcOffset = null;
		this.#timeZone = null;
		if (timeZone) {
			try {
				const local = new CalendarDateTime(t.year, t.month, t.day, t.hour, t.minute, t.second);
				const earlier = local.toDate(timeZone, 'earlier').getTime();
				const later = local.toDate(timeZone, 'later').getTime();
				// Осенью показание локальных часов повторяется. Заголовок Date различает два момента.
				const hint = httpDate ? Date.parse(httpDate) : NaN;
				const reference = Number.isFinite(hint) ? hint : receivedAt;
				const instant =
					Math.abs(later - reference) < Math.abs(earlier - reference) ? later : earlier;
				this.#utcOffset = instant - receivedAt;
				this.#timeZone = timeZone;
			} catch (error) {
				// Старый движок может ещё не знать новую зону из справочника сервера.
				if (!(error instanceof RangeError)) throw error;
			}
		}
	}

	/** Enterprise local time by the server clock. */
	now(): LocalDateTime {
		if (this.#timeZone && this.#utcOffset !== null) {
			const { year, month, day, hour, minute, second } = fromAbsolute(
				Date.now() + this.#utcOffset,
				this.#timeZone
			);
			return { year, month, day, hour, minute, second };
		}
		return this.offset === null ? nowLocal() : fromMillis(Date.now() + this.offset);
	}

	#zonedNow(timeZone: string) {
		if (this.#utcOffset !== null) {
			try {
				return fromAbsolute(Date.now() + this.#utcOffset, timeZone);
			} catch (error) {
				if (!(error instanceof RangeError)) throw error;
			}
		}
		// Без зонных данных сохраняем локальные часы, полученные с сервера.
		return fromAbsolute(asMillis(this.now()), 'UTC');
	}

	/** День предприятия меняется в полночь, в спящей вкладке — при её возвращении. */
	watchDay(timeZone: string, changed: (value: string) => void): () => void {
		let timer: ReturnType<typeof setTimeout>;
		const update = () => {
			clearTimeout(timer);
			const now = this.#zonedNow(timeZone);
			const day = toCalendarDate(now);
			changed(day.toString());
			const midnight = day.add({ days: 1 }).toDate(now.timeZone);
			timer = setTimeout(update, midnight.getTime() - now.toDate().getTime());
		};
		const resume = () => {
			if (!document.hidden) update();
		};
		update();
		document.addEventListener('visibilitychange', resume);
		return () => {
			clearTimeout(timer);
			document.removeEventListener('visibilitychange', resume);
		};
	}
}

export const serverClock = new ServerClock();
