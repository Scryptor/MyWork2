import { fireEvent } from '@testing-library/svelte';
import { vi } from 'vitest';
import { SAVE_DELAY_MS } from '#lib/app/entity-editor.svelte.js';

/** Пропускаем только паузу автосохранения после ввода в открытом диалоге. */
export async function editName(field: HTMLElement, value: string) {
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
	try {
		await fireEvent.input(field, { target: { value } });
		await vi.advanceTimersByTimeAsync(SAVE_DELAY_MS);
	} finally {
		vi.useRealTimers();
	}
}
