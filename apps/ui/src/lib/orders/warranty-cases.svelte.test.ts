import { flushSync, tick } from 'svelte';
import { it, expect, vi } from 'vitest';
import { order } from '#lib/app/fixtures.test-helper.js';
import { createWarrantyCases, type WarrantyCases } from './warranty-cases.svelte.js';

const api = vi.hoisted(() => ({ list: vi.fn(), subscribe: vi.fn() }));
vi.mock('#lib/api/orders.js', () => ({ listOrderWarrantyCases: api.list }));
vi.mock('#lib/api/order-events.js', () => ({ watchListChanges: api.subscribe }));

it.each(['заказ', 'клиент'])(
	'фоновое чтение сохраняет обращения до смены данных — %s',
	async (change) => {
		const read = Promise.withResolvers<never>();
		const items = [
			{
				id: 1,
				order_id: null,
				warranty_state: null,
				at: '2026-12-01T10:00:00',
				complaint: 'Нет изображения',
				active: true
			}
		];
		api.list
			.mockReset()
			.mockResolvedValueOnce(items)
			.mockReturnValueOnce(read.promise)
			.mockRejectedValueOnce(new Error());
		api.subscribe.mockReset().mockReturnValue(vi.fn());
		let current = $state.raw(order(1, { client_id: 2 }));
		let cases!: WarrantyCases;
		const stop = $effect.root(() => {
			cases = createWarrantyCases(() => current);
		});
		try {
			flushSync();
			await tick();
			expect(cases.items).toEqual(items);
			expect(api.subscribe).toHaveBeenCalledExactlyOnceWith('order', expect.any(Function));
			api.subscribe.mock.calls[0]?.[1]();
			flushSync();
			expect(api.list).toHaveBeenCalledTimes(2);
			expect(cases.items).toEqual(items);
			expect(cases.failed).toBe(false);
			read.reject(new Error());
			await tick();
			expect(cases.items).toEqual(items);
			expect(cases.failed).toBe(false);
			current = change === 'заказ' ? order(3, { client_id: 2 }) : order(1, { client_id: 3 });
			expect(cases.items).toBeUndefined();
			flushSync();
			await tick();
			expect(cases.failed).toBe(true);
		} finally {
			stop();
		}
	}
);
