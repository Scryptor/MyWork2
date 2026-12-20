import { flushSync, tick } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { Order } from '$api/Order';
import { ApiError } from '#lib/api/client.js';
import { client, order } from '#lib/app/fixtures.test-helper.js';
import { createOpenOrder } from './open-order.svelte.js';
import { sums } from './payments.test-helper.js';

const request = vi.hoisted(() => vi.fn());
vi.mock('#lib/app/context.svelte.js', () => ({ app: { can: () => false } }));
vi.mock('#lib/api/client.js', async (original) => ({
	...(await original<typeof import('#lib/api/client.js')>()),
	request
}));

let dispose: () => void;

function setup(keepPrevious = false) {
	const read = vi.fn(async (id: number) => order(id));
	const onopen = vi.fn();
	request.mockImplementation(async (_method: string, path: string) => {
		if (path.endsWith('/payments')) return sums();
		if (path.endsWith('/parts')) return { parts: [], total: 0 };
		const id = Number(path.split('/').pop());
		if (path.startsWith('/clients/')) return client(id);
		if (/^\/orders\/\d+$/.test(path)) return read(id);
		return [];
	});
	let state!: ReturnType<typeof createOpenOrder>;
	dispose = $effect.root(() => {
		state = createOpenOrder({ keepPrevious, busy: () => false, onopen });
	});
	flushSync();
	return { state, read, onopen };
}

afterEach(() => {
	dispose?.();
	request.mockReset();
});

it('запоздавший ответ не меняет открытый заказ, клиента и историю', async () => {
	const { state, read, onopen } = setup();
	const first = Promise.withResolvers<Order>();
	read.mockReturnValueOnce(first.promise);
	const pending = state.open(1);
	await state.open(2);
	first.resolve(order(1));
	await pending;
	await tick();
	expect(state.editor?.order.id).toBe(2);
	expect(state.client?.id).toBe(order(2).client_id);
	expect(onopen).toHaveBeenCalledExactlyOnceWith(order(2));
	read.mockClear();
	await state.open(2);
	expect(read).not.toHaveBeenCalled();
});

it.each([true, false])(
	'смена заказа сохраняет редактор и освобождает ресурсы, старый виден — %s',
	async (keep) => {
		const { state, read } = setup(keep);
		await state.open(1);
		const editor = state.editor!;
		const flush = vi.spyOn(editor, 'flush');
		const close = vi.spyOn(editor, 'dispose');
		const detach = [state.media!, state.parts!, state.payments!].map((resource) =>
			vi.spyOn(resource, 'detach')
		);
		const next = Promise.withResolvers<Order>();
		read.mockReturnValueOnce(next.promise);
		const pending = state.open(2);
		expect(state.editor).toBe(keep ? editor : null);
		next.resolve(order(2));
		await pending;
		await tick();
		expect(state.editor?.order.id).toBe(2);
		for (const stop of detach) expect(stop).toHaveBeenCalledOnce();
		expect(flush).toHaveBeenCalledOnce();
		expect(close).toHaveBeenCalledOnce();
	}
);

it('отличает отсутствие заказа от временной ошибки и очищает ошибку при новой загрузке', async () => {
	const { state, read } = setup(true);
	await state.open(1);
	read.mockRejectedValueOnce(new ApiError(404, 'not_found', 'Запись не найдена', null));
	await state.open(2);
	expect(state.notFound).toBe(true);
	expect(state.loadError).toBeTruthy();
	expect(state.editor).toBeNull();
	expect(state.client).toBeNull();
	read.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
	await state.open(3);
	expect(state.notFound).toBe(false);
	expect(state.loadError).toBeTruthy();
	await state.open(3);
	expect(state.loadError).toBeNull();
	expect(state.editor?.order.id).toBe(3);
});

it('закрытие панели отменяет ожидающий переход и не создаёт новый редактор', async () => {
	const { state, read, onopen } = setup(true);
	const next = Promise.withResolvers<Order>();
	read.mockReturnValueOnce(next.promise);
	const pending = state.open(1);
	await state.open(null);
	next.resolve(order(1));
	await pending;
	expect(onopen).not.toHaveBeenCalled();
	expect(state.editor).toBeNull();
});
