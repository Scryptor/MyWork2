import type { Order } from '$api/Order';
import type { OrderWarrantyCase } from '$api/OrderWarrantyCase';
import { watchListChanges } from '#lib/api/order-events.js';
import { onOrderChanged } from './events.js';
import { listOrderWarrantyCases } from '#lib/api/orders.js';

/** Панель и карточка используют одни и те же обращения независимо от глубины загруженной истории. */
export function createWarrantyCases(order: () => Order | null) {
	const id = $derived(order()?.id);
	const version = $derived(order()?.version);
	const owner = $derived(order()?.client_id);
	let attempt = $state(0);
	let snapshot = $state.raw<{
		id: number;
		client: number | undefined;
		items: OrderWarrantyCase[];
	} | null>(null);
	let failed = $state(false);
	const items = $derived(
		snapshot?.id === id && snapshot?.client === owner ? snapshot?.items : undefined
	);
	// У связанного обращения своя версия. Создание, смена его клиента и удаление
	// не меняют версию выданного ремонта.
	$effect(() => {
		const current = id;
		if (current === undefined) return;
		function invalidate() {
			attempt++;
		}
		const stopNetwork = watchListChanges('order', invalidate);
		const stopLocal = onOrderChanged((changed) => {
			if (changed.device?.related_order_id === current) invalidate();
		});
		return () => {
			stopLocal();
			stopNetwork();
		};
	});
	$effect(() => {
		const current = id;
		const client = owner;
		void version;
		void attempt;
		failed = false;
		if (current === undefined) {
			snapshot = null;
			return;
		}
		const controller = new AbortController();
		const { signal } = controller;
		listOrderWarrantyCases(current, signal).then(
			(items) => {
				if (!signal.aborted) snapshot = { id: current, client, items };
			},
			() => {
				if (!signal.aborted && (snapshot?.id !== current || snapshot?.client !== client)) {
					snapshot = null;
					failed = true;
				}
			}
		);
		return () => controller.abort();
	});
	return {
		get items() {
			return items;
		},
		get active() {
			return items?.find((item) => item.active);
		},
		get failed() {
			return failed;
		},
		retry() {
			attempt++;
		}
	};
}

export type WarrantyCases = ReturnType<typeof createWarrantyCases>;
