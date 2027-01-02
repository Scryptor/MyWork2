import { afterEach, describe, expect, it } from 'vitest';
import { matchShortcut } from './hotkeys.svelte.js';
import {
	captureShortcut,
	shortcutHint,
	parseShortcuts,
	SHORTCUTS_KEY,
	workspaceKeys
} from './workspace-keys.svelte.js';

afterEach(() => workspaceKeys.reset());

describe('workspace shortcuts', () => {
	it('formats names for hints and exposes system keys to assistive technology', () => {
		expect(shortcutHint('Mod+K', false)).toEqual({
			title: 'Ctrl+K',
			'aria-keyshortcuts': 'Control+K'
		});
		expect(shortcutHint('Mod+K', true)).toEqual({ title: '⌘K', 'aria-keyshortcuts': 'Meta+K' });
		expect(shortcutHint('Alt+2', true)).toEqual({ title: '⌥2', 'aria-keyshortcuts': 'Alt+2' });
	});

	it('records physical keys on both layouts and normalizes Ctrl / Command', () => {
		expect(
			captureShortcut(
				new KeyboardEvent('keydown', { code: 'KeyK', key: 'л', ctrlKey: true }),
				false
			)
		).toBe('Mod+K');
		expect(
			captureShortcut(new KeyboardEvent('keydown', { code: 'KeyK', key: 'л', metaKey: true }), true)
		).toBe('Mod+K');
		expect(
			captureShortcut(
				new KeyboardEvent('keydown', { code: 'Digit1', key: '¡', altKey: true }),
				true
			)
		).toBe('Alt+1');
		expect(
			captureShortcut(new KeyboardEvent('keydown', { code: 'Slash', key: '?', shiftKey: true }))
		).toBe('?');
		expect(
			captureShortcut(new KeyboardEvent('keydown', { code: 'ControlLeft', key: 'Control' }))
		).toBeNull();
	});

	it('оставляет AltGr и ввод через IME полю, но сохраняет Ctrl+Alt и Option на Mac', () => {
		const chord = { key: '@', code: 'KeyQ', ctrlKey: true, altKey: true };
		const altGraph = new KeyboardEvent('keydown', { ...chord, modifierAltGraph: true });
		expect(altGraph.getModifierState('AltGraph')).toBe(true);
		expect(captureShortcut(altGraph, false)).toBeNull();
		expect(matchShortcut(altGraph, 'Mod+Alt+Q', { mac: false })).toBe(false);
		const composing = new KeyboardEvent('keydown', { key: 'q', code: 'KeyQ', keyCode: 229 });
		expect(captureShortcut(composing, false)).toBeNull();
		expect(matchShortcut(composing, 'Q', { mac: false })).toBe(false);
		// В тестовых событиях и некоторых виртуальных клавиатурах нет getModifierState.
		const synthetic = chord as KeyboardEvent;
		expect(captureShortcut(synthetic, false)).toBe('Mod+Alt+Q');
		expect(matchShortcut(synthetic, 'Mod+Alt+Q', { mac: false })).toBe(true);
		const option = new KeyboardEvent('keydown', {
			key: '¡',
			code: 'Digit1',
			altKey: true,
			modifierAltGraph: true
		});
		expect(captureShortcut(option, true)).toBe('Alt+1');
		expect(matchShortcut(option, 'Alt+1', { mac: true })).toBe(true);
	});

	it('rejects a conflicting, reserved or unmodified field shortcut without losing working keys', () => {
		expect(workspaceKeys.change('find', 'Mod+P')).toBe('printAct');
		expect(workspaceKeys.change('workDone', 'Alt+1')).toBe('malfunction');
		expect(workspaceKeys.change('find', 'Mod+Enter')).toBe('reserved');
		expect(workspaceKeys.change('find', 'Mod+0')).toBe('reserved');
		expect(workspaceKeys.change('find', 'Mod+V')).toBe('reserved');
		expect(workspaceKeys.change('find', 'K')).toBe('modifier');
		expect(workspaceKeys.change('malfunction', 'J')).toBe('modifier');
		expect(workspaceKeys.value.find).toBe('Mod+F');
		expect(localStorage.getItem(SHORTCUTS_KEY)).toBeNull();
	});

	it('saves remaps, allows a freed key, recovers from malformed data and resets', () => {
		expect(workspaceKeys.change('find', 'Mod+K')).toBeNull();
		expect(workspaceKeys.change('filter', 'Mod+F')).toBeNull();
		const saved = parseShortcuts(localStorage.getItem(SHORTCUTS_KEY));
		expect(saved.find).toBe('Mod+K');
		expect(saved.filter).toBe('Mod+F');
		for (const raw of ['{', '{"find":"K"}', '{"find":"Mod+P"}', '{"find":"Alt+X+Enter"}']) {
			expect(parseShortcuts(raw).find).toBe('Mod+F');
		}
		workspaceKeys.reset();
		expect(workspaceKeys.value.find).toBe('Mod+F');
		expect(workspaceKeys.value.filter).toBe('/');
		expect(localStorage.getItem(SHORTCUTS_KEY)).toBeNull();
	});
});

it('сочетания строк не забирают ввод, стандартные команды или настроенные клавиши', () => {
	expect(workspaceKeys.acceptsMenuShortcut('Alt+8')).toBe(true);
	for (const key of ['Mod+C', 'Mod+F', 'Mod+Z', 'N', 'F', 'Alt+2', 'Shift+F10', 'Mod+Enter'])
		expect(workspaceKeys.acceptsMenuShortcut(key)).toBe(false);
	workspaceKeys.change('help', 'Alt+8');
	expect(workspaceKeys.acceptsMenuShortcut('Alt+8')).toBe(false);
});
