import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import DateRangePicker from './DateRangePicker.svelte';
import type { PeriodKind } from './period.js';

const today = '2026-12-05';

function show(kind: PeriodKind = 'month', from: string | null = null, to: string | null = null) {
	const onchange = vi.fn();
	render(DateRangePicker, { kind, from, to, today, onchange });
	return onchange;
}

const trigger = () => screen.getByRole('button', { name: /^Период/ });
async function openPicker() {
	const element = trigger();
	// JSDOM has no layout; the positioning library hides popovers whose trigger has no rects.
	vi.spyOn(element, 'getClientRects').mockReturnValue([
		element.getBoundingClientRect()
	] as unknown as DOMRectList);
	await userEvent.click(element);
	await screen.findByRole('dialog', { name: 'Период' });
}
const button = (name: string) => screen.getByRole('button', { name });
const field = (name: string) => screen.getByRole('textbox', { name });

describe('DateRangePicker', () => {
	it('stages a rolling preset across the month boundary and applies it once', async () => {
		const change = show();
		await openPicker();
		const dialog = screen.getByRole('dialog', { name: 'Период' });
		await userEvent.click(within(dialog).getByRole('button', { name: 'Последние 7 дней' }));
		expect(field('С')).toHaveValue('29.11.2026');
		expect(field('По')).toHaveValue('05.12.2026');
		expect(screen.getByText('7 дней')).toBeVisible();
		expect(screen.queryByRole('button', { name: 'Открыть календарь' })).toBeNull();
		expect(change).not.toHaveBeenCalled();
		await userEvent.click(button('Применить'));
		expect(change.mock.calls).toEqual([['last_7', null, null]]);
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	});

	it.each(['Отмена', 'Escape', 'outside'])('discards the edited range on %s', async (how) => {
		const change = show();
		await openPicker();
		await userEvent.click(button('Вчера'));
		if (how === 'Отмена') await userEvent.click(button(how));
		else if (how === 'Escape') await userEvent.keyboard('{Escape}');
		else
			await userEvent.pointer({
				keys: '[MouseLeft]',
				target: document.body,
				coords: { clientX: 80, clientY: 100 }
			});
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(change).not.toHaveBeenCalled();
		await openPicker();
		expect(button('Месяц')).toHaveAttribute('aria-pressed', 'true');
		expect(field('С')).toHaveValue('01.12.2026');
	});

	it('returns to the dates of a preset after browsing other months', async () => {
		show();
		await openPicker();
		await userEvent.click(button('Следующий месяц'));
		expect(screen.getByRole('grid', { name: 'Январь 2027' })).toBeVisible();
		await userEvent.click(button('Последние 7 дней'));
		expect(screen.getByRole('grid', { name: 'Ноябрь 2026' })).toBeVisible();
		expect(screen.queryByRole('grid', { name: 'Январь 2027' })).toBeNull();
	});

	it('rejects invalid calendar dates and reversed ranges before applying typed dates', async () => {
		const change = show();
		await openPicker();
		const first = field('С');
		await fireEvent.input(first, { target: { value: '31.02.2026' } });
		await fireEvent.blur(first);
		expect(first).toHaveAttribute('aria-invalid', 'true');
		expect(button('Применить')).toBeDisabled();
		await fireEvent.input(first, { target: { value: '06.12.2026' } });
		expect(screen.getByText('Начало периода позже конца')).toBeVisible();
		expect(button('Применить')).toBeDisabled();
		await fireEvent.input(first, { target: { value: '04.12.2026' } });
		expect(screen.getByText('2 дня')).toBeVisible();
		await userEvent.click(button('Применить'));
		expect(change.mock.calls).toEqual([['custom', '2026-12-04', '2026-12-05']]);
	});

	it('keeps an open boundary from a saved address until the user changes it', async () => {
		const change = show('custom', null, '2026-12-03');
		await openPicker();
		expect(field('С')).toHaveValue('');
		expect(field('По')).toHaveValue('03.12.2026');
		await userEvent.click(button('Применить'));
		expect(change.mock.calls).toEqual([['custom', null, '2026-12-03']]);
	});

	it('orders two reverse calendar clicks and supports a single-day range', async () => {
		const change = show();
		await openPicker();
		await userEvent.click(screen.getByRole('button', { name: /^3 декабря 2026/ }));
		expect(screen.getByText('1 день')).toBeVisible();
		await userEvent.click(screen.getByRole('button', { name: /^29 ноября 2026/ }));
		expect(field('С')).toHaveValue('29.11.2026');
		expect(field('По')).toHaveValue('03.12.2026');
		await userEvent.click(button('Применить'));
		expect(change.mock.calls).toEqual([['custom', '2026-11-29', '2026-12-03']]);
	});
});
