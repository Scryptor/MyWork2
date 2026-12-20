import { afterEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import { onReconnect, watchListChanges } from './order-events.js';
import { clearToken, setToken } from './session.js';

class Socket extends EventTarget {
	static all: Socket[] = [];
	closed = false;
	constructor(
		readonly url: URL,
		readonly protocol: string
	) {
		super();
		Socket.all.push(this);
	}
	close() {
		this.closed = true;
		this.dispatchEvent(new Event('close'));
	}
	message(data: string) {
		this.dispatchEvent(new MessageEvent('message', { data }));
	}
}

afterEach(() => {
	vi.unstubAllGlobals();
	vi.useRealTimers();
	Socket.all = [];
	clearToken();
});

it('перечитывает список после каждой подписки, приёма и обрыва связи', async () => {
	vi.useFakeTimers();
	let tickets = 0;
	vi.stubGlobal('fetch', async () => new Response(JSON.stringify(`ticket-${++tickets}`)));
	vi.stubGlobal('WebSocket', Socket);
	setToken('session-token', false, 1);
	const refresh = vi.fn();
	const reconnected = vi.fn();
	const unsubscribe = onReconnect(reconnected);
	const stop = watchListChanges('orders', refresh);
	await vi.advanceTimersByTimeAsync(0);
	const first = Socket.all[0]!;
	expect(first.protocol).toBe('ticket-1');
	expect(String(first.url)).not.toContain('session-token');
	first.message('ready');
	expect(reconnected).not.toHaveBeenCalled();
	first.message('created');
	first.message('stock');
	expect(refresh).toHaveBeenCalledTimes(2);
	first.message('updated');
	expect(refresh).toHaveBeenCalledTimes(3);
	first.close();
	await vi.advanceTimersByTimeAsync(2000);
	const second = Socket.all[1]!;
	expect(second.protocol).toBe('ticket-2');
	second.message('ready');
	expect(reconnected).toHaveBeenCalledOnce();
	unsubscribe();
	expect(refresh).toHaveBeenCalledTimes(4);
	stop();
	expect(second.closed).toBe(true);
	second.message('created');
	await vi.advanceTimersByTimeAsync(60000);
	expect(Socket.all).toHaveLength(2);
	expect(refresh).toHaveBeenCalledTimes(4);
});

it('в локальном режиме без входа не открывает сетевую подписку', async () => {
	vi.stubGlobal('WebSocket', Socket);
	const fetch = vi.fn();
	vi.stubGlobal('fetch', fetch);
	const stop = watchListChanges('orders', vi.fn());
	await Promise.resolve();
	expect(fetch).not.toHaveBeenCalled();
	expect(Socket.all).toHaveLength(0);
	stop();
});

it('фото обновляет только галереи, при переподключении перечитывает их ещё раз', async () => {
	vi.useFakeTimers();
	vi.stubGlobal('fetch', async () => new Response(JSON.stringify('ticket')));
	vi.stubGlobal('WebSocket', Socket);
	setToken('session-token', false, 1);
	const photos = vi.fn();
	const panel = vi.fn();
	const stopPhotos = watchListChanges('photo', photos);
	const stopPanel = watchListChanges('order', panel);
	try {
		await vi.advanceTimersByTimeAsync(0);
		const socket = Socket.all[0]!;
		socket.message('ready');
		socket.message('updated');
		socket.message('created');
		socket.message('stock');
		expect(photos).toHaveBeenCalledOnce();
		socket.message('photo');
		expect(photos).toHaveBeenCalledTimes(2);
		expect(panel).toHaveBeenCalledTimes(2);
		socket.close();
		await vi.advanceTimersByTimeAsync(1000);
		Socket.all[1]!.message('ready');
		expect(photos).toHaveBeenCalledTimes(3);
	} finally {
		stopPhotos();
		stopPanel();
	}
});

it('обновляет склад только при подключении и изменении складских данных', async () => {
	vi.useFakeTimers();
	vi.stubGlobal('fetch', async () => new Response(JSON.stringify('ticket')));
	vi.stubGlobal('WebSocket', Socket);
	setToken('session-token', false, 1);
	const refresh = vi.fn();
	const stop = watchListChanges('stock', refresh);
	await vi.advanceTimersByTimeAsync(0);
	const socket = Socket.all[0]!;
	socket.message('ready');
	socket.message('created');
	socket.message('updated');
	expect(refresh).toHaveBeenCalledTimes(1);
	socket.message('stock');
	expect(refresh).toHaveBeenCalledTimes(2);
	stop();
});

it('панель, список заказов и склад пользуются одной подпиской до ухода последнего слушателя', async () => {
	vi.useFakeTimers();
	vi.stubGlobal('fetch', async () => new Response(JSON.stringify('ticket')));
	vi.stubGlobal('WebSocket', Socket);
	setToken('session-token', false, 1);
	const list = vi.fn();
	const panel = vi.fn();
	const stock = vi.fn();
	const stopList = watchListChanges('orders', list);
	const stopPanel = watchListChanges('order', panel);
	const stopStock = watchListChanges('stock', stock);
	await vi.advanceTimersByTimeAsync(0);
	expect(Socket.all).toHaveLength(1);
	const socket = Socket.all[0]!;
	socket.message('ready');
	socket.message('created');
	expect(list).toHaveBeenCalledTimes(2);
	expect(panel).toHaveBeenCalledOnce();
	stopPanel();
	socket.message('updated');
	expect(panel).toHaveBeenCalledOnce();
	expect(list).toHaveBeenCalledTimes(3);
	stopList();
	expect(socket.closed).toBe(false);
	socket.message('stock');
	expect(stock).toHaveBeenCalledTimes(2);
	stopStock();
	expect(socket.closed).toBe(true);
});

it('при смене сеанса отменяет отложенные обновления списков', async () => {
	vi.useFakeTimers();
	vi.stubGlobal('fetch', async () => new Response(JSON.stringify('ticket')));
	vi.stubGlobal('WebSocket', Socket);
	setToken('test-token', false, 1);
	const refresh = vi.fn();
	const stop = watchListChanges('stock', refresh, 300);
	try {
		await vi.advanceTimersByTimeAsync(0);
		Socket.all[0]!.message('stock');
		resetSession();
		await vi.advanceTimersByTimeAsync(300);
		expect(refresh).not.toHaveBeenCalled();
	} finally {
		stop();
	}
});
