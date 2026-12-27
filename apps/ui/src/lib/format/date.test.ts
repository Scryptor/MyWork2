// @vitest-environment node
import { describe, expect, it } from 'vitest';
import {
	dayNumber,
	replaceDay,
	formatDate,
	formatDateRange,
	formatDay,
	formatDayMonth,
	formatFull,
	formatMonthYear,
	formatRelative,
	localDateTimeValue,
	parseLocalDateTime
} from './date.js';

const now = { year: 2026, month: 11, day: 15, hour: 12, minute: 0, second: 0 };

describe('parseLocalDateTime', () => {
	it('parses', () => {
		expect(parseLocalDateTime('2026-11-15T10:24:00')).toEqual({
			year: 2026,
			month: 11,
			day: 15,
			hour: 10,
			minute: 24,
			second: 0
		});
		expect(parseLocalDateTime('2026-11-15T10:24:00.123')?.minute).toBe(24);
		expect(parseLocalDateTime('2026-11-15T10:24')).not.toBeNull();
		expect(parseLocalDateTime('2026-11-15 10:24:00')).not.toBeNull();
		expect(parseLocalDateTime('2026-11-15')).toEqual({
			year: 2026,
			month: 11,
			day: 15,
			hour: 0,
			minute: 0,
			second: 0
		});
	});
	it('rejects', () => {
		expect(parseLocalDateTime('2026-02-30T10:00:00')).toBeNull();
		expect(parseLocalDateTime('мусор')).toBeNull();
	});
});

describe('formatRelative', () => {
	it('formats', () => {
		expect(formatRelative('2026-11-15T10:24:00', now)).toBe('сегодня 10:24');
		expect(formatRelative('2026-11-14T17:02:00', now)).toBe('вчера 17:02');
		expect(formatRelative('2026-11-12T09:51:00', now)).toBe('12 ноя 09:51');
		expect(formatRelative('2026-05-03T09:05:00', now)).toBe('3 мая 09:05');
		expect(formatRelative('2026-11-16T09:00:00', now)).toBe('16 ноя 09:00');
		expect(formatRelative('2024-11-12T09:51:00', now)).toBe('12.11.2024');
		expect(formatRelative('мусор', now)).toBe('мусор');
		expect(
			formatRelative('2025-12-31T23:00:00', {
				year: 2026,
				month: 1,
				day: 1,
				hour: 8,
				minute: 0,
				second: 0
			})
		).toBe('вчера 23:00');
	});
});

describe('formatFull / formatDate', () => {
	it('дата без времени совпадает с местной полуночью того же дня', () => {
		expect(formatDate('2027-01-31')).toBe('31.01.2027');
		expect(formatDate('2027-01-31')).toBe(formatDate('2027-01-31T00:00:00'));
	});

	it('formats', () => {
		expect(formatFull('2024-11-12T09:51:00')).toBe('12 ноября 2024, 09:51');
		expect(formatDate('2024-11-12T09:51:00')).toBe('12.11.2024');
	});
});

describe('dayNumber', () => {
	it('differs by one for consecutive days and ignores the time', () => {
		const a = { ...now, hour: 23, minute: 59 };
		const b = { ...now, day: 14, hour: 0, minute: 0 };
		expect(dayNumber(a) - dayNumber(b)).toBe(1);
	});
});

describe('formatDay', () => {
	it('formats a moment already parsed as the date', () => {
		expect(formatDay({ year: 2026, month: 3, day: 7, hour: 9, minute: 5, second: 0 })).toBe(
			'07.03.2026'
		);
	});
});

describe('local days', () => {
	it('передаёт местное время мастерской до секунды без сдвига часового пояса', () => {
		expect(
			localDateTimeValue({ year: 2026, month: 3, day: 1, hour: 0, minute: 5, second: 6 })
		).toBe('2026-03-01T00:05:06');
	});

	it('isoDay and startOfDay write a day as the server takes it', async () => {
		const { isoDay, startOfDay } = await import('./date.js');
		expect(isoDay({ year: 2026, month: 3, day: 7, hour: 9, minute: 5, second: 1 })).toBe(
			'2026-03-07'
		);
		expect(startOfDay('2026-03-07')).toBe('2026-03-07T00:00:00');
	});
});

describe('chart labels', () => {
	it('a day is «25.11», a month is «ноя 2026»', () => {
		expect(formatDayMonth('2026-11-25')).toBe('25.11');
		expect(formatMonthYear('2026-11-01')).toBe('ноя 2026');
		expect(formatMonthYear('2027-01-01')).toBe('янв 2027');
	});

	it('what is not a date stays as it is', () => {
		expect(formatDayMonth('вчера')).toBe('вчера');
		expect(formatMonthYear('вчера')).toBe('вчера');
	});
});

describe('formatDateRange', () => {
	it.each([
		['2026-12-01', '2026-12-01', '1 декабря 2026'],
		['2026-12-01', '2026-12-05', '1–5 декабря 2026'],
		['2026-11-30', '2026-12-05', '30 ноября – 5 декабря 2026'],
		['2025-12-30', '2026-01-03', '30 декабря 2025 – 3 января 2026']
	])('formats %s through %s', (from, to, expected) => {
		expect(formatDateRange(from, to)).toBe(expected);
	});
});

it('правка дня сохраняет местное время до секунды, новая дата начинается в полночь', () => {
	expect(replaceDay('2026-03-01T23:59:48', '2026-02-28')).toBe('2026-02-28T23:59:48');
	expect(replaceDay(null, '2026-02-28')).toBe('2026-02-28T00:00:00');
});
