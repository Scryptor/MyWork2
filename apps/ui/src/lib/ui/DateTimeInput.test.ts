import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import Harness from './DateTimeInputHarness.test-helper.svelte';

const dayInput = () => screen.getByRole('textbox', { name: 'Крайний срок' });
const timeInput = () => screen.getByRole('textbox', { name: 'Время' });
function state(value: string | null, invalid: boolean) {
	expect(screen.getByTestId('value')).toHaveTextContent(JSON.stringify(value));
	expect(screen.getByTestId('invalid')).toHaveTextContent(String(invalid));
}

it('сохраняет время при смене дня и позволяет полностью убрать срок', async () => {
	render(Harness, { value: '2026-12-05T17:10' });
	expect(dayInput()).toHaveValue('05.12.2026');
	expect(
		within(screen.getByRole('group', { name: 'Крайний срок' })).getByRole('textbox', {
			name: 'Время'
		})
	).toHaveValue('17:10');
	await fireEvent.input(dayInput(), { target: { value: '31.12.2026' } });
	state('2026-12-31T17:10', false);
	await userEvent.clear(dayInput());
	state(null, true);
	expect(timeInput()).toHaveValue('17:10');
	await userEvent.clear(timeInput());
	state(null, false);
});

it('принимает цифры с телефонной клавиатуры и показывает часы с двоеточием', async () => {
	render(Harness, { value: null });
	await userEvent.type(timeInput(), '0905');
	state(null, true);
	await userEvent.tab();
	expect(timeInput()).toHaveValue('09:05');
	await userEvent.type(dayInput(), '15.11.2026');
	state('2026-11-15T09:05', false);
});

it('не отдаёт прежний срок, сохраняя некорректный и неполный ввод', async () => {
	const { rerender } = render(Harness, { value: '2026-12-05T15:00' });
	await fireEvent.input(timeInput(), { target: { value: '153' } });
	state(null, true);
	await fireEvent.input(timeInput(), { target: { value: '25:01' } });
	await fireEvent.blur(timeInput());
	expect(timeInput()).toHaveAttribute('aria-invalid', 'true');
	expect(timeInput()).toHaveValue('25:01');
	state(null, true);
	await fireEvent.input(timeInput(), { target: { value: '15:42' } });
	state('2026-12-05T15:42', false);
	await fireEvent.input(dayInput(), { target: { value: '31.02.2026' } });
	expect(dayInput()).toHaveValue('31.02.2026');
	state(null, true);
	// День совпадает с последней корректной датой, но введённое после неё «31.02» надо сбросить.
	await rerender({ value: '2026-12-05T08:30' });
	expect(dayInput()).toHaveValue('05.12.2026');
	expect(timeInput()).toHaveValue('08:30');
	state('2026-12-05T08:30', false);
});
