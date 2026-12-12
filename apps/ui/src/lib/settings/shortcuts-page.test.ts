import { render, screen } from '@testing-library/svelte';
import { flushSync } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { installScanner, SCAN_GAP_MS } from '#lib/design/scanner.js';
import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
import Page from '../../routes/(app)/settings/shortcuts/+page.svelte';

afterEach(() => {
	vi.useRealTimers();
	workspaceKeys.reset();
});

function recorder() {
	render(Page);
	const button = screen.getByRole('button', { name: 'Изменить сочетание «Принять устройство»' });
	button.click();
	flushSync();
	return (key: string, code: string) => {
		button.dispatchEvent(
			new KeyboardEvent('keydown', { key, code, bubbles: true, cancelable: true })
		);
		flushSync();
	};
}

it('штрихкод в режиме записи не меняет назначение и не открывает заказ', () => {
	vi.useFakeTimers();
	const press = recorder();
	const scan = vi.fn();
	const stop = installScanner(scan);
	try {
		for (const digit of '123456789012') {
			press(digit, 'Digit' + digit);
			vi.advanceTimersByTime(10);
		}
		press('Enter', 'Enter');
		vi.advanceTimersByTime(SCAN_GAP_MS + 1);
		expect(workspaceKeys.value.intake).toBe('N');
		expect(scan).not.toHaveBeenCalled();
		expect(screen.queryByRole('alert')).toBeNull();
		press('8', 'Digit8');
		vi.advanceTimersByTime(SCAN_GAP_MS + 1);
		expect(workspaceKeys.value.intake).toBe('8');
	} finally {
		stop();
	}
});

it('Esc во время ожидания одиночной клавиши отменяет запись', () => {
	vi.useFakeTimers();
	const press = recorder();
	press('л', 'KeyK');
	press('Escape', 'Escape');
	vi.advanceTimersByTime(SCAN_GAP_MS + 1);
	expect(workspaceKeys.value.intake).toBe('N');
});
