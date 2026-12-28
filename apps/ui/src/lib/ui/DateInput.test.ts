import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import DateInput from './DateInput.svelte';
import Harness from './FieldHarness.test-helper.svelte';

const DATE_ERROR = 'Введите дату, например 15.11.2026';
const RANGE_ERROR = 'Дата вне допустимого диапазона';

describe('DateInput', () => {
	it.each([
		{ min: '2026-12-10', dateMax: undefined },
		{ min: undefined, dateMax: '2026-12-03' }
	])('расширение диапазона принимает ранее отклонённую дату %o', async (bounds) => {
		const { rerender } = render(Harness, { kind: 'date', date: null, ...bounds });
		const field = screen.getByLabelText('Дата');
		await userEvent.type(field, '05.12.2026');
		await userEvent.tab();
		expect(screen.getByText(RANGE_ERROR)).toBeVisible();
		expect(screen.getByTestId('out')).toHaveTextContent('null');
		await rerender({ min: '2026-12-01', dateMax: '2026-12-08' });
		expect(screen.getByTestId('out')).toHaveTextContent('"2026-12-05"');
		expect(screen.queryByText(RANGE_ERROR)).toBeNull();
		expect(screen.getByTestId('invalid')).toHaveTextContent('false');
		await userEvent.click(field);
		await userEvent.tab();
		expect(field).toHaveValue('05.12.2026');
		expect(screen.getByTestId('out')).toHaveTextContent('"2026-12-05"');
	});

	it('не помечает ранее принятую дату ошибочной при сужении диапазона', async () => {
		const { rerender } = render(Harness, { kind: 'date', date: '2026-12-05' });
		await rerender({ min: '2026-12-10' });
		expect(screen.getByTestId('invalid')).toHaveTextContent('false');
		expect(screen.getByLabelText('Дата')).toHaveValue('05.12.2026');
	});

	it('`invalid` follows the typed text; the error shows on leaving the field, the date is taken then', async () => {
		render(Harness, { kind: 'date', date: null });
		const input = screen.getByLabelText('Дата');
		await userEvent.click(input);
		await userEvent.type(input, '31.02.2026');
		expect(screen.getByTestId('invalid')).toHaveTextContent('true');
		expect(screen.queryByText(DATE_ERROR)).toBeNull();
		await userEvent.tab();
		expect(screen.getByText(DATE_ERROR)).toBeInTheDocument();
		expect(input).toHaveAttribute('aria-invalid', 'true');
		expect(screen.getByTestId('out')).toHaveTextContent('null');

		await userEvent.clear(input);
		await userEvent.type(input, '15.11.2026');
		expect(screen.getByTestId('invalid')).toHaveTextContent('false');
		await userEvent.tab();
		expect(screen.queryByText(DATE_ERROR)).toBeNull();
		expect(screen.getByTestId('out')).toHaveTextContent('"2026-11-15"');
	});
	it('a date out of range is invalid too and keeps the value', async () => {
		render(Harness, { kind: 'date', date: '2026-03-01', min: '2026-01-01' });
		const input = screen.getByLabelText('Дата');
		await userEvent.click(input);
		(input as HTMLInputElement).setSelectionRange(0, 10);
		await userEvent.keyboard('31.12.2025');
		expect(screen.getByTestId('invalid')).toHaveTextContent('true');
		await userEvent.keyboard('{Enter}');
		expect(screen.getByText(RANGE_ERROR)).toBeInTheDocument();
		expect(screen.getByTestId('out')).toHaveTextContent('"2026-03-01"');
	});
	it('a date from outside clears a wrong text', async () => {
		const { rerender } = render(Harness, { kind: 'date', date: '2026-03-01' });
		const input = screen.getByLabelText('Дата');
		await userEvent.clear(input);
		await userEvent.type(input, '99.99.2026');
		await userEvent.tab();
		expect(screen.getByTestId('invalid')).toHaveTextContent('true');
		await rerender({ date: '2026-11-15' });
		expect(screen.getByTestId('invalid')).toHaveTextContent('false');
		expect(input).toHaveValue('15.11.2026');
		expect(screen.queryByText(DATE_ERROR)).toBeNull();
	});
	it('updates value on every keystroke that makes a valid date', async () => {
		render(Harness, { kind: 'date', date: null });
		const input = screen.getByLabelText('Дата');
		await userEvent.click(input);
		await userEvent.type(input, '15.11.2026');
		expect(input).toHaveFocus();
		expect(screen.getByTestId('out')).toHaveTextContent('"2026-11-15"');
		await userEvent.type(input, '7');
		expect(screen.getByTestId('invalid')).toHaveTextContent('true');
		expect(screen.queryByText(DATE_ERROR)).toBeNull();
		expect(screen.getByTestId('out')).toHaveTextContent('"2026-11-15"');
		await userEvent.tab();
		expect(screen.getByText(DATE_ERROR)).toBeInTheDocument();
	});
	it('keeps typed text while focused when value changes from outside; leaving shows the value', async () => {
		const { rerender } = render(Harness, { kind: 'date', date: '2026-03-01' });
		const input = screen.getByLabelText('Дата');
		await userEvent.click(input);
		await userEvent.clear(input);
		await userEvent.type(input, '15.11.2026');
		await rerender({ date: '2026-12-31' }); // a late server answer
		expect(input).toHaveFocus();
		expect(input).toHaveValue('15.11.2026');
		await userEvent.tab();
		expect(input).toHaveValue('31.12.2026');
		expect(screen.getByTestId('out')).toHaveTextContent('"2026-12-31"');
	});
});

async function openCalendar() {
	const trigger = screen.getByRole('button', { name: 'Открыть календарь' });
	const anchor = trigger.parentElement!;
	vi.spyOn(anchor, 'getClientRects').mockReturnValue([
		anchor.getBoundingClientRect()
	] as unknown as DOMRectList);
	await userEvent.click(trigger);
	return screen.findByRole('dialog', { name: 'Дата' });
}

describe('календарь поля даты', () => {
	it('клик по дню меняет дату и сохраняет формат дд.мм.гггг', async () => {
		render(DateInput, { value: '2026-11-29', label: 'Дата' });
		const popup = await openCalendar();
		await userEvent.click(within(popup).getByRole('button', { name: '15 ноября 2026 г.' }));
		expect(screen.getByRole('textbox', { name: 'Дата' })).toHaveValue('15.11.2026');
	});
	it('показывает один месяц, выделяет одно значение и возвращает фокус после выбора', async () => {
		render(DateInput, { value: '2026-11-29', label: 'Дата', today: '2026-11-16' });
		const popup = await openCalendar();
		const grid = within(popup).getByRole('grid', { name: 'Ноябрь 2026' });
		expect(within(popup).getAllByRole('grid')).toHaveLength(1);
		expect(grid).not.toHaveAttribute('aria-multiselectable', 'true');
		expect(within(grid).getAllByRole('gridcell', { selected: true })).toHaveLength(1);
		const chosen = within(grid).getByRole('button', { name: '29 ноября 2026 г.' });
		expect(chosen.closest('[role="gridcell"]')).toHaveAttribute('aria-selected', 'true');
		await waitFor(() => expect(chosen).toHaveFocus());
		expect(within(grid).getByRole('button', { name: '16 ноября 2026 г.' })).toHaveAttribute(
			'aria-current',
			'date'
		);
		await userEvent.keyboard('{ArrowRight}{ArrowRight}{Enter}');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(screen.getByRole('textbox', { name: 'Дата' })).toHaveValue('01.12.2026');
		await waitFor(() =>
			expect(screen.getByRole('button', { name: 'Открыть календарь' })).toHaveFocus()
		);
	});
	it('закрывает календарь при клике в дату и сразу принимает ручной ввод', async () => {
		render(DateInput, { value: null, label: 'Дата', today: '2026-11-16' });
		await openCalendar();
		const input = screen.getByRole('textbox', { name: 'Дата' });
		await userEvent.click(input);
		await userEvent.keyboard('20.11.2026');
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(input).toHaveFocus();
		expect(input).toHaveValue('20.11.2026');
	});

	it('оставляет фокус в соседнем поле при переходе из открытого календаря', async () => {
		render(DateInput, { value: null, label: 'Дата', today: '2026-11-16' });
		const time = document.createElement('input');
		document.body.appendChild(time);
		try {
			await openCalendar();
			await userEvent.pointer({
				keys: '[MouseLeft]',
				target: time,
				coords: { clientX: 80, clientY: 100 }
			});
			await userEvent.keyboard('15:00');
			await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
			expect(time).toHaveFocus();
			expect(time).toHaveValue('15:00');
		} finally {
			time.remove();
		}
	});

	it('ограничивает начало, конец и переход на месяц даже при пустом значении', async () => {
		render(DateInput, {
			value: null,
			label: 'Дата',
			today: '2026-01-05',
			min: '2026-02-10',
			max: '2026-03-03'
		});
		const popup = await openCalendar();
		const byName = (name: string) => within(popup).getByRole('button', { name });
		expect(byName('9 февраля 2026 г.')).toBeDisabled();
		await waitFor(() => expect(byName('10 февраля 2026 г.')).toHaveFocus());
		await userEvent.keyboard('{Home}');
		expect(byName('10 февраля 2026 г.')).toHaveFocus();
		await userEvent.keyboard('{PageDown}');
		await waitFor(() => expect(byName('3 марта 2026 г.')).toHaveFocus());
		expect(byName('4 марта 2026 г.')).toBeDisabled();
		expect(byName('Следующий месяц')).toHaveAttribute('aria-disabled', 'true');
		await userEvent.keyboard('{Escape}');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(screen.getByRole('textbox', { name: 'Дата' })).toHaveValue('');
	});
	it('при каждом открытии берёт текущую дату предприятия, если день не задан', async () => {
		const now = vi.spyOn(serverClock, 'now');
		try {
			const instant = { year: 2026, month: 12, day: 31, hour: 23, minute: 59, second: 58 };
			now.mockReturnValue(instant);
			render(DateInput, { value: null, label: 'Дата' });
			let popup = await openCalendar();
			expect(within(popup).getByRole('button', { name: '31 декабря 2026 г.' })).toHaveAttribute(
				'aria-current',
				'date'
			);
			await userEvent.keyboard('{Escape}');
			await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
			now.mockReturnValue({ ...instant, year: 2027, month: 1, day: 1 });
			popup = await openCalendar();
			expect(within(popup).getByRole('button', { name: '1 января 2027 г.' })).toHaveAttribute(
				'aria-current',
				'date'
			);
		} finally {
			now.mockRestore();
		}
	});
});
