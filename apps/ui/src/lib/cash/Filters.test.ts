import userEvent from '@testing-library/user-event';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { beforeEach, afterEach, expect, it, vi } from 'vitest';
import { FILTER_MS } from '#lib/app/list-filter.svelte.js';
import { __resetHotkeysForTests } from '#lib/design/hotkeys.svelte.js';
import Filters from './FiltersHarness.test-helper.svelte';

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	vi.useRealTimers();
	__resetHotkeysForTests();
});
const search = () => screen.getByRole('searchbox', { name: 'Поиск по кассе' });

it('смена вида операции до паузы сохраняет набранное', async () => {
	const onview = vi.fn();
	render(Filters, { onview });
	await fireEvent.click(screen.getByRole('button', { name: 'Фильтры' }));
	await fireEvent.input(search(), { target: { value: 'иванов' } });
	const kind = screen.getByRole('combobox', { name: 'Вид операции' });
	kind.focus();
	await fireEvent.keyDown(kind, { key: 'Enter', code: 'Enter' });
	await userEvent
		.setup({ advanceTimers: vi.advanceTimersByTime })
		.click(screen.getByText('Расход', { selector: '[role="option"]' }));
	expect(onview).toHaveBeenCalledExactlyOnceWith(
		expect.objectContaining({ kind: 'expense', search: 'иванов' })
	);
	await vi.advanceTimersByTimeAsync(FILTER_MS + 10);
	expect(onview).toHaveBeenCalledOnce();
	expect(search()).toHaveValue('иванов');
});

it('после паузы адрес и поле сохраняют завершающий пробел, сброс отменяет ожидание', async () => {
	const onview = vi.fn();
	render(Filters, { onview });
	await fireEvent.input(search(), { target: { value: 'иванов ' } });
	await vi.advanceTimersByTimeAsync(FILTER_MS + 10);
	expect(onview).toHaveBeenCalledWith(expect.objectContaining({ search: 'иванов ' }));
	expect(search()).toHaveValue('иванов ');
	await fireEvent.input(search(), { target: { value: 'иванов п' } });
	await fireEvent.click(screen.getByRole('button', { name: 'Сбросить фильтры' }));
	await vi.advanceTimersByTimeAsync(FILTER_MS + 10);
	expect(onview).toHaveBeenCalledTimes(2);
	expect(search()).toHaveValue('');
});

it('клавиша / ставит фокус в поиск по кассе', async () => {
	render(Filters, { onview: vi.fn() });
	window.dispatchEvent(new KeyboardEvent('keydown', { key: '/', code: 'Slash', bubbles: true }));
	await vi.advanceTimersByTimeAsync(1000);
	expect(search()).toHaveFocus();
});
