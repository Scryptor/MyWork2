import userEvent from '@testing-library/user-event';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import { layers } from '#lib/design/layers.svelte.js';
import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
import Textarea from './Textarea.svelte';

afterEach(() => workspaceKeys.reset());

it('пересчитывает высоту при изменении ширины, в том числе после скрытия', () => {
	let notify = () => {};
	const disconnect = vi.fn();
	vi.stubGlobal(
		'ResizeObserver',
		class {
			constructor(callback: () => void) {
				notify = callback;
			}
			observe() {}
			disconnect = disconnect;
		}
	);
	try {
		const { unmount } = render(Textarea, { value: 'Новая строка', label: 'Заметка' });
		const field = screen.getByRole('textbox');
		field.style.lineHeight = '20px';
		let width = 180;
		let height = 100;
		Object.defineProperties(field, {
			offsetWidth: { get: () => width },
			scrollHeight: { get: () => height }
		});
		notify();
		expect(field.style.height).toBe('100px');
		height = 120;
		notify();
		expect(field.style.height).toBe('100px');
		width = 0;
		notify();
		width = 180;
		notify();
		expect(field.style.height).toBe('120px');
		unmount();
		expect(disconnect).toHaveBeenCalledOnce();
	} finally {
		vi.unstubAllGlobals();
	}
});

it('shows and follows the current shortcut only for a field in the active layer', async () => {
	render(Textarea, {
		value: '',
		label: 'Неисправность',
		focusShortcut: workspaceKeys.value.malfunction
	});
	const field = screen.getByRole('textbox', { name: 'Неисправность' });
	expect(screen.getByText('Alt 1')).toBeVisible();
	const modal = document.createElement('div');
	document.body.append(modal);
	const close = layers.open(
		'modal',
		() => {},
		() => modal
	);
	const inner = render(Textarea, {
		props: { value: '', label: 'Выполненные работы', focusShortcut: 'Alt+2' },
		target: modal
	});
	const work = screen.getByRole('textbox', { name: 'Выполненные работы' });
	try {
		await fireEvent.keyDown(window, { key: '1', code: 'Digit1', altKey: true });
		expect(field).not.toHaveFocus();
		expect(field).toHaveAttribute('aria-keyshortcuts', 'Alt+1');
		await fireEvent.keyDown(window, { key: '2', code: 'Digit2', altKey: true });
		expect(work).toHaveFocus();
		await inner.rerender({ focusShortcut: 'Alt+4' });
		await tick();
		expect(screen.getByText('Alt 4')).toBeVisible();
		expect(work).toHaveAttribute('title', 'Alt+4');
		work.blur();
		await fireEvent.keyDown(window, { key: '2', code: 'Digit2', altKey: true });
		expect(work).not.toHaveFocus();
		await fireEvent.keyDown(window, { key: '4', code: 'Digit4', altKey: true });
		expect(work).toHaveFocus();
	} finally {
		close();
		inner.unmount();
		modal.remove();
	}
	await fireEvent.keyDown(window, { key: '1', code: 'Digit1', altKey: true });
	expect(field).toHaveFocus();
});

it('в режиме чтения доступно выделение с клавиатуры без изменения договора', async () => {
	const user = userEvent.setup();
	const text = '  Договор\nВторая строка  ';
	render(Textarea, { value: text, label: 'Договор', readonly: true });
	const field = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Договор' });
	await user.tab();
	expect(field).toHaveFocus();
	await user.keyboard('{Control>}a{/Control}');
	expect(field.value.slice(field.selectionStart, field.selectionEnd)).toBe(text);
	await user.keyboard('{Backspace}x');
	expect(field).toHaveValue(text);
});

it('Backspace в поле для чтения не уводит назад, в обычном поле стирает текст', async () => {
	const user = userEvent.setup();
	const { rerender } = render(Textarea, { value: 'Слово', readonly: true });
	const field = screen.getByRole('textbox');
	expect(await fireEvent.keyDown(field, { key: 'Backspace' })).toBe(false);
	await rerender({ readonly: false });
	await user.click(field);
	await user.keyboard('{End}{Backspace}');
	expect(field).toHaveValue('Слов');
});
