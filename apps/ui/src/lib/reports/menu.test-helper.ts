import { fireEvent } from '@testing-library/svelte';
import { expect } from 'vitest';
import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';

export async function menuCommand(target: HTMLElement, label: string) {
	await fireEvent.contextMenu(target);
	const menu = menuRuntime.current!;
	const item = menu.items.find((entry) => entry.label === label);
	expect(item, label).toBeDefined();
	return () => menuRuntime.select(menu, item!);
}
