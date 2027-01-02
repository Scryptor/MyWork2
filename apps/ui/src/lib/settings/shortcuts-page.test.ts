import { render, screen } from '@testing-library/svelte';
import { flushSync } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { installScanner, SCAN_GAP_MS } from '#lib/design/scanner.js';
import { menuPreferences } from '#lib/context-menu/preferences.svelte.js';
import { useMenuLocks } from '#lib/context-menu/locks.test-helper.js';
import { SHORTCUTS_KEY, workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
import Page from '../../routes/(app)/settings/shortcuts/+page.svelte';

useMenuLocks();

afterEach(() => {
	vi.useRealTimers();
	menuPreferences.reset();
	workspaceKeys.reset();
	localStorage.clear();
});

it.each(['назначение', 'сброс'])(
	'не занимает сочетание вложенного пункта меню — %s',
	async (action) => {
		const reset = action === 'сброс';
		if (reset) workspaceKeys.change('malfunction', 'Alt+9');
		const shortcut = reset ? 'Alt+1' : 'Alt+8';
		await menuPreferences.load(null);
		await menuPreferences.save({
			version: 1,
			sections: {
				orders: [
					{
						kind: 'group',
						label: 'Клиент',
						children: [
							{ kind: 'text', label: 'Для согласования', template: '{заказ.номер}', shortcut }
						]
					}
				]
			}
		});
		const original = localStorage.getItem(SHORTCUTS_KEY);
		render(Page);
		if (reset) screen.getByRole('button', { name: 'Вернуть стандартные сочетания' }).click();
		else {
			const button = screen.getByRole('button', {
				name: 'Изменить сочетание «Справка по клавишам»'
			});
			button.click();
			flushSync();
			button.dispatchEvent(
				new KeyboardEvent('keydown', {
					key: '8',
					code: 'Digit8',
					altKey: true,
					bubbles: true,
					cancelable: true
				})
			);
		}
		flushSync();
		expect(workspaceKeys.value.help).toBe('?');
		expect(workspaceKeys.value.malfunction).toBe(reset ? 'Alt+9' : 'Alt+1');
		expect(localStorage.getItem(SHORTCUTS_KEY)).toBe(original);
		const alert = screen.getByRole('alert');
		expect(alert).toHaveTextContent(shortcut);
		expect(alert).toHaveTextContent('Для согласования');
		expect(alert).toHaveTextContent('Заказы');
		menuPreferences.reset();
		expect(workspaceKeys.change('help', shortcut)).toBeNull();
	}
);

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
