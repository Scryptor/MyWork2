import type { Order } from '$api/Order';
import type { OrderWarrantyCase } from '$api/OrderWarrantyCase';
import { listOrderWarrantyCases } from '#lib/api/orders.js';

/** Панель и карточка используют одни и те же обращения независимо от глубины загруженной истории. */
export function createWarrantyCases(order: () => Order | null) {
	const id = $derived(order()?.id);
	const version = $derived(order()?.version);
	let attempt = $state(0);
	let snapshot = $state.raw<{ id: number; items: OrderWarrantyCase[] } | null>(null);
	let failed = $state(false);
	const items = $derived(snapshot?.id === id ? snapshot?.items : undefined);
	$effect(() => {
		const current = id;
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
				if (!signal.aborted) snapshot = { id: current, items };
			},
			() => {
				if (!signal.aborted) failed = true;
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
