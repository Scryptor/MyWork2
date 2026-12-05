import { render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import CommandPalette from './CommandPalette.svelte';

// jsdom does not measure the command list when the dialog opens.
beforeEach(() => {
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
		}
	);
});
afterEach(() => {
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
});

it.each([
	['Win32', 'ctrlKey'],
	['MacIntel', 'metaKey']
])('opens the search and consumes the find shortcut on %s', async (platform, modifier) => {
	vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform);
	render(CommandPalette, { open: false, query: '', groups: [], onselect: vi.fn() });
	const press = (key: string) => {
		const event = new KeyboardEvent('keydown', {
			key,
			code: `Key${key.toUpperCase()}`,
			[modifier]: true,
			bubbles: true,
			cancelable: true
		});
		document.body.dispatchEvent(event);
		return event;
	};

	expect(press('k').defaultPrevented).toBe(false);
	expect(press('f').defaultPrevented).toBe(true);
	expect(await screen.findByRole('dialog', { name: 'Найти или выполнить' })).toBeVisible();
});
