import { beginFailure } from '#lib/support/journal.js';
import { batched } from '#lib/app/batched.js';
import { onSessionReset } from '#lib/app/session-reset.js';
import { apiUrl, request } from './client.js';
import { getToken } from './session.js';

type Topic = 'orders' | 'order' | 'stock' | 'photo';
type Listener = { topic: Topic; refresh: () => void; cancel?: () => void };
let listeners: Listener[] = [];
let stop: (() => void) | undefined;
const reconnects = new Set<() => void>();

/** Наблюдение не открывает сокет и действует при смене раздела. */
export function onReconnect(run: () => void): () => void {
	reconnects.add(run);
	return () => void reconnects.delete(run);
}

function closeSubscription() {
	stop?.();
	stop = undefined;
	for (const listener of listeners) listener.cancel?.();
	listeners = [];
}

onSessionReset(closeSubscription);

/** Общий сокет вкладки. Для больших списков wait задаёт интервал объединения событий в мс. */
export function watchListChanges(topic: Topic, refresh: () => void, wait?: number): () => void {
	if (!getToken()) return () => {};
	const group = wait === undefined ? undefined : batched(refresh, wait);
	const listener: Listener = group
		? { topic, refresh: group.call, cancel: group.cancel }
		: { topic, refresh };
	listeners = [...listeners, listener];
	stop ??= subscribe();
	return () => {
		listener.cancel?.();
		listeners = listeners.filter((item) => item !== listener);
		if (!listeners.length) closeSubscription();
	};
}

function dispatch(event: string) {
	for (const { topic, refresh } of listeners) {
		if (
			event === 'ready' ||
			(event === 'stock' && topic === 'stock') ||
			(event === 'photo' && topic === 'photo') ||
			(event === 'updated' && (topic === 'orders' || topic === 'order')) ||
			(event === 'created' && topic === 'orders')
		)
			refresh();
	}
}

function subscribe(): () => void {
	let attempt: AbortController | undefined;
	let socket: WebSocket | undefined;
	let retry: ReturnType<typeof setTimeout> | undefined;
	let delay = 500;
	let hadConnection = false;

	function disconnect() {
		clearTimeout(retry);
		attempt?.abort();
		socket?.close();
		socket = undefined;
	}

	async function connect() {
		disconnect();
		if (!getToken()) return;
		const { signal } = (attempt = new AbortController());
		const record = beginFailure('Подписка на изменения');
		function reconnect(reason?: unknown) {
			if (signal.aborted) return;
			record(reason instanceof CloseEvent ? 'Соединение прервано · ' + reason.code : reason);
			retry = setTimeout(connect, delay);
			delay = Math.min(delay * 2, 30_000);
		}
		try {
			const ticket = await request<string>('POST', '/orders/events', { signal });
			if (signal.aborted) return;
			const url = new URL(apiUrl('/orders/events'), window.location.href);
			url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
			socket = new WebSocket(url, ticket);
			let ready = false;
			socket.addEventListener('message', (event) => {
				if (signal.aborted || !getToken()) return;
				// Билет уже погашен, подписка установлена. Перечитываем и при первом подключении,
				// и после обрыва: в промежутке между запросом списка и подпиской могли принять заказ.
				if (event.data === 'ready' && !ready) {
					delay = 500;
					ready = true;
					if (hadConnection) for (const run of reconnects) run();
					hadConnection = true;
				}
				dispatch(event.data);
			});
			socket.addEventListener('close', reconnect, { once: true });
		} catch (error) {
			reconnect(error);
		}
	}

	const resume = (e: PageTransitionEvent) => {
		if (e.persisted) void connect();
	};
	window.addEventListener('online', connect);
	window.addEventListener('pagehide', disconnect);
	window.addEventListener('pageshow', resume);
	void connect();
	return () => {
		window.removeEventListener('online', connect);
		window.removeEventListener('pagehide', disconnect);
		window.removeEventListener('pageshow', resume);
		disconnect();
	};
}
