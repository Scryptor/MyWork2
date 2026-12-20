import { untrack } from 'svelte';
import type { Client } from '$api/Client';
import type { Order } from '$api/Order';
import { ApiError, errorMessage } from '#lib/api/client.js';
import { getClient } from '#lib/api/clients.js';
import { getOrder } from '#lib/api/orders.js';
import { closeEditor } from './actions.svelte.js';
import { createOrderEditor, watchOpenOrder, type OrderEditor } from './editor.svelte.js';
import { onOrderChanged } from './events.js';
import { createOrderParts, type OrderPartsState } from './parts.svelte.js';
import { createOrderPayments, paymentScope, type OrderPaymentsState } from './payments.svelte.js';
import { createOrderMedia, type OrderMedia } from './photos.svelte.js';

/** У панели и карточки один порядок загрузки, сохранения и смены заказа. */
export function createOpenOrder(opts: {
	keepPrevious?: boolean;
	busy: () => boolean;
	onswap?: () => void;
	onopen?: (order: Order) => void | Promise<void>;
}) {
	let editor = $state.raw<OrderEditor | null>(null);
	let client = $state.raw<Client | null>(null);
	let media = $state.raw<OrderMedia | null>(null);
	let parts = $state.raw<OrderPartsState | null>(null);
	let payments = $state.raw<OrderPaymentsState | null>(null);
	let loadError = $state<string | null>(null);
	let notFound = $state(false);
	let token = 0;

	async function loadClient(id: number) {
		try {
			const found = await getClient(id);
			if (editor?.order.client_id === id && (client?.id !== id || found.version >= client.version))
				client = found;
		} catch {
			// Нет прав или связи — в заказе останется номер клиента.
		}
	}

	function swap(next: OrderEditor | null) {
		opts.onswap?.();
		const old = editor;
		editor = next;
		media?.detach();
		parts?.detach();
		payments?.detach();
		media = next ? createOrderMedia(next.order.id) : null;
		parts = next ? createOrderParts(next.order.id) : null;
		payments = next
			? createOrderPayments(next.order.id, paymentScope, { editor: next, loadClient })
			: null;
		void parts?.load();
		void payments?.load();
		// В панели можно дописать текст, пока загружается следующий заказ.
		if (old) closeEditor(old);
	}

	async function open(id: number | null) {
		const mine = ++token;
		if (editor?.order.id === id) return;
		loadError = null;
		notFound = false;
		if (id === null || !opts.keepPrevious) swap(null);
		if (id === null) {
			client = null;
			return;
		}
		let current: Order;
		try {
			current = await getOrder(id);
		} catch (error) {
			if (mine !== token) return;
			if (editor) swap(null);
			notFound = error instanceof ApiError && error.status === 404;
			loadError = errorMessage(error);
			return;
		}
		if (mine !== token) return;
		swap(createOrderEditor(current));
		if (client?.id !== current.client_id) void loadClient(current.client_id);
		await opts.onopen?.(current);
	}

	$effect(() => onOrderChanged((order) => editor?.receive(order)));
	$effect(() => watchOpenOrder(editor, opts.busy, { loadClient, payments, parts }));
	$effect(
		() => () =>
			untrack(() => {
				token += 1;
				swap(null);
			})
	);

	return {
		get editor() {
			return editor;
		},
		get client() {
			return client?.id === editor?.order.client_id ? client : null;
		},
		get media() {
			return media;
		},
		get parts() {
			return parts;
		},
		get payments() {
			return payments;
		},
		get loadError() {
			return loadError;
		},
		get notFound() {
			return notFound;
		},
		open
	};
}
