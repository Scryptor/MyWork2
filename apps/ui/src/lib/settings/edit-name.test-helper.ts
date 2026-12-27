import userEvent from '@testing-library/user-event';
import { expect, type Mock, vi } from 'vitest';
import { SAVE_DELAY_MS } from '#lib/app/entity-editor.svelte.js';

/** Пропускаем только паузу автосохранения после ввода в открытом диалоге. */
export async function editName(field: HTMLElement, value: string, save: Mock) {
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
	try {
		const ui = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
		await ui.clear(field);
		await ui.type(field, value);
		await vi.advanceTimersByTimeAsync(SAVE_DELAY_MS - 1);
		expect(save).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1);
	} finally {
		vi.useRealTimers();
	}
}
