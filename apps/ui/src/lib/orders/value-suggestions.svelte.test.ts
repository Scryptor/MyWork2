import { flushSync } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { orderValues } from '#lib/api/orders.js';
import { createValueSuggestions } from './value-suggestions.svelte.js';

vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn() }));
let stop: (() => void) | undefined;
beforeEach(() => {
	vi.useFakeTimers();
	vi.mocked(orderValues).mockReset().mockResolvedValue(['А 10']);
});
afterEach(() => {
	stop?.();
	vi.useRealTimers();
});

function setup(enabled = true) {
	const form = $state({ text: '', brand: 'Марка', enabled });
	let result!: ReturnType<typeof createValueSuggestions>;
	stop = $effect.root(() => {
		result = createValueSuggestions({
			field: 'model',
			text: () => form.text,
			brand: () => form.brand,
			enabled: () => form.enabled
		});
	});
	flushSync();
	return { form, result };
}

it('после быстрых правок ждёт 200 мс и не показывает запоздалый ответ', async () => {
	const old = Promise.withResolvers<string[]>();
	vi.mocked(orderValues).mockReturnValueOnce(old.promise);
	const { form, result } = setup();
	flushSync(() => {
		form.text = 'А';
	});
	await vi.advanceTimersByTimeAsync(150);
	flushSync(() => {
		form.text = ' А 1 ';
	});
	await vi.advanceTimersByTimeAsync(199);
	expect(orderValues).not.toHaveBeenCalled();
	await vi.advanceTimersByTimeAsync(1);
	expect(orderValues).toHaveBeenCalledTimes(1);
	expect(orderValues).toHaveBeenCalledWith('model', 'А 1', 'Марка', expect.any(AbortSignal));
	const signal = vi.mocked(orderValues).mock.calls[0]![3]!;
	flushSync(() => {
		form.text = 'А 10';
	});
	expect(signal.aborted).toBe(true);
	await vi.advanceTimersByTimeAsync(200);
	old.resolve(['Старая модель']);
	await old.promise;
	expect(result.values).toEqual(['А 10']);
});

it('сохраняет модели во время ввода и при ошибке, очищает их при смене бренда', async () => {
	const { form, result } = setup();
	await vi.advanceTimersByTimeAsync(200);
	vi.mocked(orderValues).mockRejectedValueOnce(new Error('Нет связи'));
	flushSync(() => {
		form.text = 'Б';
	});
	expect(result.values).toEqual(['А 10']);
	await vi.advanceTimersByTimeAsync(200);
	expect(result.values).toEqual(['А 10']);
	flushSync(() => {
		form.brand = 'Другая';
	});
	expect(result.values).toEqual([]);
});

it('не запрашивает значения закрытого поля и отменяет запрос при закрытии', async () => {
	const { form } = setup(false);
	await vi.advanceTimersByTimeAsync(300);
	expect(orderValues).not.toHaveBeenCalled();
	flushSync(() => {
		form.enabled = true;
	});
	await vi.advanceTimersByTimeAsync(200);
	const signal = vi.mocked(orderValues).mock.calls[0]![3]!;
	flushSync(() => {
		form.enabled = false;
	});
	expect(signal.aborted).toBe(true);
});
