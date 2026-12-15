import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it } from 'vitest';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import OrderDateTime from './OrderDateTime.svelte';

const button = (name: string | RegExp) => screen.getByRole('button', { name });
const hours = () => screen.getByRole('textbox', { name: 'Часы' });
const minutes = () => screen.getByRole('textbox', { name: 'Минуты' });
const calendar = () => button(/Выбрать день в календаре/);

function open(value = '2024-03-01T10:11:12', disabled = false) {
	let invalid = false;
	render(OrderDateTime, {
		label: 'Дата приёма',
		disabled,
		get value() {
			return value;
		},
		set value(v) {
			value = v;
		},
		get invalid() {
			return invalid;
		},
		set invalid(v) {
			invalid = v;
		}
	});
	return () => ({ value, invalid });
}

beforeEach(() => serverClock.sync('2024-03-01T10:11:01'));

it('вчера и сегодня меняют только день по часам мастерской, включая 29 февраля', async () => {
	const read = open();
	expect(button('Сегодня')).toHaveAttribute('aria-pressed', 'true');
	await userEvent.click(button('Вчера'));
	expect(read()).toEqual({ value: '2024-02-29T10:11:12', invalid: false });
	expect(calendar()).toHaveTextContent('29.02.2024');
	await userEvent.click(button('Сегодня'));
	expect(read()).toEqual({ value: '2024-03-01T10:11:12', invalid: false });
});

it('в календаре недоступны будущие дни, стрелка и Enter выбирают день без потери секунд', async () => {
	const read = open();
	await userEvent.click(calendar());
	expect(button('2 марта 2024 г.')).toBeDisabled();
	expect(button('1 марта 2024 г.')).toHaveFocus();
	await userEvent.keyboard('{ArrowLeft}{ArrowLeft}{Enter}');
	expect(read().value).toBe('2024-02-28T10:11:12');
	expect(screen.queryByRole('grid')).toBeNull();
	expect(calendar()).toHaveFocus();
});

it('выбор часа открывает минуты с шагом пять, стрелки уточняют время до минуты', async () => {
	const read = open('2024-02-29T10:11:12');
	await userEvent.click(hours());
	expect(screen.getAllByRole('button', { name: /^Часы / })).toHaveLength(24);
	await userEvent.click(button('Часы 19'));
	expect(screen.getAllByRole('button', { name: /^Минуты / })).toHaveLength(12);
	await userEvent.click(button('Минуты 50'));
	expect(read()).toEqual({ value: '2024-02-29T19:50:00', invalid: false });
	await userEvent.click(button('Увеличить минуты'));
	expect(read().value).toBe('2024-02-29T19:51:00');
	await userEvent.click(button('Уменьшить часы'));
	expect(read().value).toBe('2024-02-29T18:51:00');
});

it('цифры подряд заполняют оба поля, возврат к прежней минуте сохраняет секунды', async () => {
	const read = open('2024-02-29T19:50:36');
	hours().focus();
	await userEvent.keyboard('1951');
	expect(minutes()).toHaveFocus();
	expect(read().value).toBe('2024-02-29T19:51:00');
	await userEvent.keyboard('{ArrowDown}');
	expect(read().value).toBe('2024-02-29T19:50:36');
	hours().focus();
	await userEvent.keyboard('7:03');
	expect(hours()).toHaveValue('07');
	expect(read().value).toBe('2024-02-29T07:03:00');
});

it('первый Escape закрывает сетку и возвращает фокус, следующий получает форма', async () => {
	const read = open();
	await userEvent.click(calendar());
	expect(await fireEvent.keyDown(document.activeElement!, { key: 'Escape' })).toBe(false);
	expect(calendar()).toHaveFocus();
	expect(screen.queryByRole('grid')).toBeNull();
	hours().focus();
	await userEvent.keyboard('{Alt>}{ArrowDown}{/Alt}');
	expect(button('Часы 10')).toHaveFocus();
	expect(await fireEvent.keyDown(document.activeElement!, { key: 'Escape' })).toBe(false);
	expect(hours()).toHaveFocus();
	expect(screen.queryByRole('button', { name: 'Часы 10' })).toBeNull();
	expect(await fireEvent.keyDown(hours(), { key: 'Escape' })).toBe(true);
	expect(read().value).toBe('2024-03-01T10:11:12');
});

it('не разрешает неполное, неверное и будущее время, сравнивает с точностью до минуты', async () => {
	const read = open();
	await userEvent.clear(minutes());
	expect(read().invalid).toBe(true);
	await userEvent.keyboard('60');
	expect(minutes()).toHaveAttribute('aria-invalid', 'true');
	expect(read().invalid).toBe(true);
	await userEvent.clear(minutes());
	await userEvent.keyboard('12');
	expect(read().invalid).toBe(true);
	expect(screen.getByRole('alert')).toHaveTextContent(/ещё не наступило/);
	await userEvent.click(button('Вчера'));
	expect(read()).toEqual({ value: '2024-02-29T10:12:00', invalid: false });
	expect(screen.queryByRole('alert')).toBeNull();
});

it('запрещает ввод и выбор при сохранении', () => {
	open('2024-02-29T19:50:36', true);
	expect(hours()).toBeDisabled();
	expect(minutes()).toBeDisabled();
	for (const b of screen.getAllByRole('button')) expect(b).toBeDisabled();
});
