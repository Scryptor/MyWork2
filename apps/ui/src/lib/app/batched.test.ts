// @vitest-environment node
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { batched } from './batched.js';

beforeEach(() => {
	vi.useFakeTimers();
});
afterEach(() => {
	vi.useRealTimers();
});

it('выполняет пять быстрых вызовов один раз через 300 мс от первого', () => {
	const run = vi.fn();
	const batch = batched(run);
	for (let i = 0; i < 5; i++) {
		batch.call();
		vi.advanceTimersByTime(20);
	}
	vi.advanceTimersByTime(199);
	expect(run).not.toHaveBeenCalled();
	vi.advanceTimersByTime(1);
	expect(run).toHaveBeenCalledOnce();
});

it('не откладывает обновление при непрерывной серии', () => {
	const run = vi.fn();
	const batch = batched(run);
	for (let i = 1; i <= 12; i++) {
		batch.call();
		vi.advanceTimersByTime(50);
		expect(run).toHaveBeenCalledTimes(Math.floor(i / 6));
	}
});

it('отменяет отложенный вызов и допускает последующий запуск', () => {
	const run = vi.fn();
	const batch = batched(run, 160);
	batch.call();
	batch.cancel();
	vi.advanceTimersByTime(160);
	expect(run).not.toHaveBeenCalled();
	batch.call();
	vi.advanceTimersByTime(160);
	expect(run).toHaveBeenCalledOnce();
});
