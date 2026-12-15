import { afterEach, expect, it, vi } from 'vitest';
import { serverClock } from './server-clock.svelte.js';

afterEach(() => vi.useRealTimers());

it('now follows server time plus elapsed local time', () => {
	vi.useFakeTimers();
	vi.setSystemTime(new Date('2026-01-01T00:00:00Z'));
	serverClock.sync('2026-11-15T10:24:00');
	vi.advanceTimersByTime(90_000);
	expect(serverClock.now()).toMatchObject({
		year: 2026,
		month: 11,
		day: 15,
		hour: 10,
		minute: 25,
		second: 30
	});
});

it('falls back to local time before the first sync and ignores garbage', async () => {
	vi.resetModules();
	const { serverClock } = await import('./server-clock.svelte.js');
	vi.useFakeTimers();
	vi.setSystemTime(new Date(2026, 5, 1, 12, 0, 0));
	serverClock.sync('not a date');
	expect(serverClock.now()).toMatchObject({ year: 2026, month: 6, day: 1, hour: 12 });
});

it('updates the enterprise day at midnight, resumes on visibility and stops on cleanup', () => {
	vi.useFakeTimers();
	vi.setSystemTime(new Date('2026-12-20T13:00:00Z'));
	serverClock.sync('2026-11-30T23:59:58', 'Europe/Moscow');
	const changed = vi.fn();
	const stop = serverClock.watchDay('Europe/Moscow', changed);
	expect(changed).toHaveBeenLastCalledWith('2026-11-30');
	vi.advanceTimersByTime(2_000);
	expect(changed).toHaveBeenLastCalledWith('2026-12-01');
	// A suspended tab may return before its delayed timer fires.
	vi.setSystemTime(new Date('2026-12-23T13:00:00Z'));
	document.dispatchEvent(new Event('visibilitychange'));
	expect(changed).toHaveBeenLastCalledWith('2026-12-03');
	stop();
	const calls = changed.mock.calls.length;
	vi.advanceTimersByTime(2 * 86_400_000);
	document.dispatchEvent(new Event('visibilitychange'));
	expect(changed).toHaveBeenCalledTimes(calls);
});

it.each([
	['2026-03-29', '2026-03-30', 23],
	['2026-10-25', '2026-10-26', 25]
] as const)(
	'uses the real midnight in Berlin after the clock change on %s',
	(day, nextDay, hours) => {
		vi.useFakeTimers();
		vi.setSystemTime(new Date('2031-04-04T19:00:00Z'));
		serverClock.sync(`${day}T00:00:00`, 'Europe/Berlin');
		const changed = vi.fn();
		const stop = serverClock.watchDay('Europe/Berlin', changed);
		try {
			expect(changed).toHaveBeenLastCalledWith(day);
			vi.advanceTimersByTime(hours * 3_600_000 - 1);
			expect(changed).toHaveBeenLastCalledWith(day);
			vi.advanceTimersByTime(1);
			expect(changed).toHaveBeenLastCalledWith(nextDay);
			// В открытом выборе времени и в календаре должен наступить один и тот же день.
			const [year, month, dayOfMonth] = nextDay.split('-').map(Number);
			expect(serverClock.now()).toEqual({
				year,
				month,
				day: dayOfMonth,
				hour: 0,
				minute: 0,
				second: 0
			});
		} finally {
			stop();
		}
	}
);

it('resumes in the enterprise timezone after sleeping through daylight-saving time', () => {
	vi.useFakeTimers();
	vi.setSystemTime(new Date('2029-01-01T22:00:00Z'));
	serverClock.sync('2026-03-28T23:30:00', 'Europe/Berlin');
	const changed = vi.fn();
	const stop = serverClock.watchDay('Europe/Berlin', changed);
	try {
		vi.setSystemTime(new Date('2029-01-02T21:40:00Z'));
		document.dispatchEvent(new Event('visibilitychange'));
		expect(changed).toHaveBeenLastCalledWith('2026-03-30');
	} finally {
		stop();
	}
});

it('uses the HTTP date to distinguish two occurrences of 02:30 after a backward clock change', () => {
	vi.useFakeTimers();
	vi.setSystemTime(new Date('2031-04-04T19:00:00Z'));
	serverClock.sync(
		'2026-10-25T02:30:00',
		'Europe/Berlin',
		Date.now(),
		'Sun, 25 Oct 2026 01:30:00 GMT'
	);
	const changed = vi.fn();
	const stop = serverClock.watchDay('Europe/Berlin', changed);
	try {
		vi.advanceTimersByTime(21.5 * 3_600_000);
		expect(changed).toHaveBeenLastCalledWith('2026-10-26');
	} finally {
		stop();
	}
});
