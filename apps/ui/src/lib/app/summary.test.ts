// @vitest-environment node
import type { OrderSummary } from '$api/OrderSummary';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { STATUSES } from './fixtures.test-helper.js';
import {
	SUMMARY_GAP_MS,
	attentionCounts,
	createSummary,
	currentOrderCount
} from './summary.svelte.js';

const summaryOf = (need_call: number): OrderSummary => ({
	by_status: [
		{ status_id: 1, count: 4 },
		{ status_id: 2, count: 3 },
		{ status_id: 3, count: 10 },
		{ status_id: 4, count: 9 }
	],
	need_call,
	need_parts: 0,
	overdue_diagnostics: 2,
	stale_ready: 0
});

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('summary', () => {
	it('asks at once, then at most once a second with the newest point', async () => {
		const fetcher = vi.fn(async (point: number | null) => summaryOf(point ?? 0));
		const s = createSummary(fetcher, async () => 4);
		s.refresh(null);
		await vi.advanceTimersByTimeAsync(0);
		expect(fetcher.mock.calls).toEqual([[null]]);
		expect(s.current?.need_call).toBe(0);
		s.refresh(1);
		s.refresh(2);
		await vi.advanceTimersByTimeAsync(SUMMARY_GAP_MS - 1);
		expect(fetcher).toHaveBeenCalledTimes(1);
		await vi.advanceTimersByTimeAsync(1);
		expect(fetcher.mock.calls).toEqual([[null], [2]]);
		expect(s.current?.need_call).toBe(2);
	});

	it('a late answer to an older request does not replace a newer one; a failure keeps the last', async () => {
		const answers: ((v: OrderSummary) => void)[] = [];
		const fetcher = vi.fn<(point: number | null) => Promise<OrderSummary>>(
			() => new Promise<OrderSummary>((done) => answers.push(done))
		);
		const s = createSummary(fetcher, async () => 4);
		s.refresh(null);
		await vi.advanceTimersByTimeAsync(SUMMARY_GAP_MS);
		s.refresh(1);
		await vi.advanceTimersByTimeAsync(0);
		answers[1]!(summaryOf(1));
		answers[0]!(summaryOf(9));
		await vi.advanceTimersByTimeAsync(0);
		expect(s.current?.need_call).toBe(1);

		fetcher.mockRejectedValueOnce(new Error('Нет связи с сервером'));
		await vi.advanceTimersByTimeAsync(SUMMARY_GAP_MS);
		s.refresh(1);
		await vi.advanceTimersByTimeAsync(0);
		expect(s.current?.need_call).toBe(1);
	});

	it('срок и счётчик обновляются вместе, запоздалый ответ другой точки их не заменяет', async () => {
		const first = Promise.withResolvers<number>();
		const readDays = vi.fn(async () => 7).mockReturnValueOnce(first.promise);
		const s = createSummary(async (point) => summaryOf(point ?? 0), readDays);
		s.refresh(1);
		await vi.advanceTimersByTimeAsync(0);
		expect(s.current).toBeNull();
		s.refresh(2);
		await vi.advanceTimersByTimeAsync(SUMMARY_GAP_MS);
		expect(s.current?.need_call).toBe(2);
		expect(s.diagnosticsDays).toBe(7);
		first.resolve(4);
		await vi.advanceTimersByTimeAsync(0);
		expect(s.current?.need_call).toBe(2);
		expect(s.diagnosticsDays).toBe(7);
		s.reset();
		expect(s.diagnosticsDays).toBeNull();
	});

	it('без просрочек срок не запрашивается, при отказе настроек свежие счётчики доступны', async () => {
		const readDays = vi.fn(async () => 4);
		const s = createSummary(
			async (point) => ({ ...summaryOf(3), overdue_diagnostics: point ?? 0 }),
			readDays
		);
		s.refresh(null);
		await vi.advanceTimersByTimeAsync(0);
		expect(readDays).not.toHaveBeenCalled();
		s.refresh(1);
		await vi.advanceTimersByTimeAsync(SUMMARY_GAP_MS);
		expect(s.diagnosticsDays).toBe(4);
		readDays.mockRejectedValueOnce(new Error('Нет связи с сервером'));
		s.refresh(2);
		await vi.advanceTimersByTimeAsync(SUMMARY_GAP_MS);
		expect(s.current?.overdue_diagnostics).toBe(2);
		expect(s.current?.need_call).toBe(3);
		expect(s.diagnosticsDays).toBeNull();
	});

	it('счётчик «Заказы» включает готовые заказы с архивным статусом и исключает выданные', () => {
		const statuses = STATUSES.map((s) => ({
			...s,
			archived: s.kind === 'ready' || s.kind === 'issued'
		}));
		expect(currentOrderCount(summaryOf(5), statuses)).toBe(17);
		expect(currentOrderCount(null, statuses)).toBeUndefined();
	});

	it('счётчики «Требуют внимания» соответствуют сводке', () => {
		expect(attentionCounts(summaryOf(5))).toEqual({
			call: 5,
			parts: 0,
			longDiagnostics: 2,
			longReady: 0
		});
		expect(attentionCounts(null)).toBeNull();
	});
});
