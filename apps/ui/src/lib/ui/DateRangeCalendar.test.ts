import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import DateRangeCalendar from './DateRangeCalendar.svelte';

const defaults = {
	today: '2026-12-05',
	anchor: '2026-12-05',
	from: '2026-11-29',
	to: '2026-12-05'
};
const day = (label: string) => screen.getByRole('button', { name: label });
const selected = (button: HTMLElement) =>
	button.closest('[role="gridcell"]')?.getAttribute('aria-selected');

describe('DateRangeCalendar', () => {
	it('displays two consecutive Monday-first months ending at the anchor, without duplicate dates', () => {
		render(DateRangeCalendar, { props: { ...defaults, onday: vi.fn() } });
		const grids = screen.getAllByRole('grid');
		expect(grids).toHaveLength(2);
		expect(grids.map((g) => g.getAttribute('aria-label'))).toEqual(['Ноябрь 2026', 'Декабрь 2026']);
		expect(
			within(grids[0]!)
				.getAllByRole('columnheader')
				.map((cell) => cell.textContent?.trim().toLowerCase())
		).toEqual(['пн', 'вт', 'ср', 'чт', 'пт', 'сб', 'вс']);
		expect(grids.flatMap((g) => within(g).getAllByRole('button'))).toHaveLength(61);
		expect(day('5 декабря 2026 г.')).toHaveAttribute('aria-current', 'date');
	});

	it('shows both included bounds and the days between months', async () => {
		const { rerender } = render(DateRangeCalendar, { props: { ...defaults, onday: vi.fn() } });
		expect(selected(day('28 ноября 2026 г.'))).toBe('false');
		expect(selected(day('29 ноября 2026 г.'))).toBe('true');
		expect(selected(day('1 декабря 2026 г.'))).toBe('true');
		expect(selected(day('5 декабря 2026 г.'))).toBe('true');
		expect(selected(day('6 декабря 2026 г.'))).toBe('false');
		await rerender({ ...defaults, from: null, onday: vi.fn() });
		expect(selected(day('4 декабря 2026 г.'))).toBe('false');
		expect(selected(day('5 декабря 2026 г.'))).toBe('true');
		await rerender({ ...defaults, from: null, to: null, onday: vi.fn() });
		expect(selected(day('5 декабря 2026 г.'))).toBe('false');
	});

	it('reports a day for every selection including the second click on the same day', async () => {
		const onday = vi.fn();
		render(DateRangeCalendar, { props: { ...defaults, onday } });
		await userEvent.click(day('5 декабря 2026 г.'));
		await userEvent.click(day('5 декабря 2026 г.'));
		await userEvent.click(day('29 ноября 2026 г.'));
		expect(onday.mock.calls).toEqual([['2026-12-05'], ['2026-12-05'], ['2026-11-29']]);
	});

	it('moves one month per arrow, keeps the range, and follows a new external anchor', async () => {
		const onday = vi.fn();
		const { rerender } = render(DateRangeCalendar, { props: { ...defaults, onday } });
		await userEvent.click(screen.getByRole('button', { name: 'Следующий месяц' }));
		expect(screen.getByRole('grid', { name: 'Январь 2027' })).toBeVisible();
		expect(selected(day('5 декабря 2026 г.'))).toBe('true');
		await userEvent.click(screen.getByRole('button', { name: 'Предыдущий месяц' }));
		expect(screen.getByRole('grid', { name: 'Ноябрь 2026' })).toBeVisible();
		await rerender({ ...defaults, anchor: '2024-02-29', onday });
		expect(day('29 февраля 2024 г.')).toBeVisible();
		expect(onday).not.toHaveBeenCalled();
	});

	it('moves focus across months with arrows, then selects the focused date with Enter', async () => {
		const onday = vi.fn();
		render(DateRangeCalendar, { props: { ...defaults, onday } });
		day('30 ноября 2026 г.').focus();
		await userEvent.keyboard('{ArrowRight}');
		expect(day('1 декабря 2026 г.')).toHaveFocus();
		await userEvent.keyboard('{Enter}');
		expect(onday.mock.calls).toEqual([['2026-12-01']]);
	});
	it.each([
		['1 ноября 2026 г.', '{ArrowLeft}', '31 октября 2026 г.'],
		['31 декабря 2026 г.', '{ArrowRight}', '1 января 2027 г.'],
		['2 ноября 2026 г.', '{ArrowUp}', '26 октября 2026 г.'],
		['31 декабря 2026 г.', '{ArrowDown}', '7 января 2027 г.'],
		['1 ноября 2026 г.', '{Home}', '26 октября 2026 г.'],
		['31 декабря 2026 г.', '{End}', '3 января 2027 г.'],
		['30 ноября 2026 г.', '{PageUp}', '30 октября 2026 г.'],
		['31 декабря 2026 г.', '{PageDown}', '31 января 2027 г.']
	])(
		'moves from %s with %s to %s without modifying the selected period',
		async (before, key, after) => {
			const onday = vi.fn();
			render(DateRangeCalendar, { props: { ...defaults, onday } });
			day(before).focus();
			await userEvent.keyboard(key);
			const active = await screen.findByRole('button', { name: after });
			expect(active).toHaveFocus();
			expect(active).toHaveAttribute('tabindex', '0');
			expect(onday).not.toHaveBeenCalled();
			expect(selected(active)).toBe('false');
			await userEvent.keyboard('{Enter}');
			expect(onday).toHaveBeenCalledTimes(1);
		}
	);

	it('clamps a month jump to the last available day', async () => {
		render(DateRangeCalendar, { props: { ...defaults, anchor: '2024-03-31', onday: vi.fn() } });
		day('31 марта 2024 г.').focus();
		await userEvent.keyboard('{PageUp}');
		expect(day('29 февраля 2024 г.')).toHaveFocus();
	});
});
