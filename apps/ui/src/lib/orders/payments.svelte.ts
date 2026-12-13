import { untrack } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import type { NewOrderPayment } from '$api/NewOrderPayment';
import type { OrderPayment } from '$api/OrderPayment';
import type { OrderPayments } from '$api/OrderPayments';
import { ApiError, errorMessage } from '#lib/api/client.js';
import {
	addOrderPayment,
	listOrderPayments,
	orderPaymentStatus,
	removeOrderPayment
} from '#lib/api/orders.js';
import { app } from '#lib/app/context.svelte.js';
import { readStorage, removeStorage, writeStorage } from '#lib/design/storage.js';
import { uncertainWrite, writeContext } from './write-context.js';
import { newDraftKey } from '#lib/intake/draft.js';
import { ru } from '#lib/i18n/ru.js';
import { emitOrderPaid } from './events.js';

type PaymentInput = Omit<NewOrderPayment, 'request_key'>;

export interface OrderPaymentsState {
	readonly orderId: number;
	readonly payments: readonly OrderPayment[];
	readonly paid: number;
	readonly prepayment: number;
	readonly loaded: boolean;
	readonly loading: boolean;
	readonly error: string | null;
	readonly adding: boolean;
	readonly verifying?: boolean;
	readonly notice?: string | null;
	readonly revision: number;
	isRemoving(paymentId: number): boolean;
	load(): Promise<void>;
	add(payment: PaymentInput): Promise<void>;
	remove(paymentId: number): Promise<void>;
	detach(): void;
}

/** Во время записи или перечитывания платежей точный остаток ещё неизвестен. */
export function paymentsReady(p: OrderPaymentsState | null): p is OrderPaymentsState {
	return (
		!!p?.loaded &&
		!p.loading &&
		!p.error &&
		!p.adding &&
		!p.payments.some((row) => p.isRemoving(row.id))
	);
}

export function paymentScope() {
	if (!app.can('cash')) return null;
	return JSON.stringify([app.server?.vps_id ?? location.origin, app.me?.user_id ?? null]);
}

export function createOrderPayments(
	orderId: number,
	resolveScope?: () => string | null
): OrderPaymentsState {
	let snapshot = $state.raw<OrderPayments | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let adding = $state(false);
	let verifying = $state(false);
	let notice = $state<string | null>(null);
	let revision = $state(0);
	let active = true;
	let sequence = 0;
	let pendingAdd: Promise<void> | null = null;
	let lost: (NewOrderPayment & { current: () => boolean }) | null = null;
	const removing = new SvelteMap<number, Promise<void>>();
	let writes = Promise.resolve();

	const scope = resolveScope ? untrack(resolveScope) : null;
	const marker = scope ? `mw.payment.${scope}.${orderId}` : null;
	const sameContext = () => active && (!resolveScope || (!!scope && resolveScope() === scope));
	const t = ru.order.payments;

	// На диске остаётся только ключ для сверки. Форму и данные сеанса не сохраняем.
	function clearMarker(key: string) {
		if (marker && readStorage(marker) === key) removeStorage(marker);
		if (lost?.request_key === key) lost = null;
	}

	function checked(answer: OrderPayments) {
		if (
			!Array.isArray(answer?.payments) ||
			typeof answer.paid !== 'number' ||
			typeof answer.prepayment !== 'number'
		) {
			throw new Error(ru.api.failed);
		}
		return answer;
	}

	function accept(answer: OrderPayments) {
		snapshot = checked(answer);
		error = null;
		loading = false;
		emitOrderPaid(orderId, { paid: answer.paid, prepayment: answer.prepayment });
	}

	async function load() {
		const mine = ++sequence;
		loading = true;
		try {
			const key =
				!adding && sameContext() ? (lost?.request_key ?? (marker && readStorage(marker))) : null;
			const result = key ? await orderPaymentStatus(orderId, key) : null;
			if (key && result !== 'unknown' && result !== 'removed' && result !== 'recorded')
				throw new Error(ru.api.failed);
			if (!active || mine !== sequence) return;
			const answer = await listOrderPayments(orderId);
			if (active && mine === sequence) {
				accept(answer);
				if (key && result && !adding && sameContext()) {
					notice = t[result];
					if (result !== 'unknown' || !lost) clearMarker(key);
				}
			}
		} catch (e) {
			if (active && mine === sequence) error = errorMessage(e);
		} finally {
			if (active && mine === sequence) loading = false;
		}
	}

	// Ответ записи содержит все платежи. Последовательные записи сохраняют порядок этих ответов.
	function write(operation: () => Promise<OrderPayments>) {
		const context = writeContext(sameContext);
		const next = writes.then(async () => {
			if (!active) return;
			if (!context.active())
				throw new ApiError(401, 'unauthenticated', ru.auth.sessionChanged, null);
			const answer = await operation();
			if (!context.active()) return;
			sequence += 1;
			accept(answer);
			revision += 1;
		});
		writes = next.catch(() => {});
		return next;
	}

	function add(input: PaymentInput) {
		if (pendingAdd) return pendingAdd;
		const same =
			lost &&
			input.day === lost.day &&
			input.payment_method === lost.payment_method &&
			input.payment_time === lost.payment_time &&
			input.amount === lost.amount &&
			input.received_by === lost.received_by;
		const payment: NewOrderPayment = {
			...input,
			request_key: same ? lost!.request_key : newDraftKey()
		};
		const previous = lost;
		const context = writeContext(sameContext);
		adding = true;
		notice = null;

		async function reconcile(key: string) {
			verifying = true;
			try {
				const result = await orderPaymentStatus(orderId, key);
				if (!context.active())
					throw new ApiError(401, 'unauthenticated', ru.auth.sessionChanged, null);
				if (result === 'unknown') return null;
				if (result !== 'removed' && result !== 'recorded') throw new Error(ru.api.failed);
				const answer = checked(await listOrderPayments(orderId));
				notice = t[result];
				clearMarker(key);
				return answer;
			} finally {
				verifying = false;
			}
		}

		async function send(retry: boolean): Promise<OrderPayments> {
			const key = payment.request_key;
			if (marker) writeStorage(marker, key);
			try {
				const answer = checked(await addOrderPayment(orderId, payment));
				clearMarker(key);
				return answer;
			} catch (e) {
				if (!uncertainWrite(e)) {
					clearMarker(key);
					throw e;
				}
				lost = { ...payment, current: context.active };
				if (context.active()) {
					const answer = await reconcile(key);
					if (answer) return answer;
					if (!retry && context.mayRetry()) return send(true);
				}
				throw e;
			}
		}

		pendingAdd = write(async () => {
			if (previous) {
				const answer = await reconcile(previous.request_key);
				if (answer) return answer;
				if (!previous.current())
					throw new ApiError(401, 'unauthenticated', ru.auth.sessionChanged, null);
				clearMarker(previous.request_key);
			}
			return send(false);
		})
			.catch((e: unknown) => {
				if (active && lost) error = errorMessage(e);
				throw e;
			})
			.finally(() => {
				pendingAdd = null;
				adding = false;
			});
		return pendingAdd;
	}

	function remove(paymentId: number) {
		const pending = removing.get(paymentId);
		if (pending) return pending;
		const next = write(async () => {
			try {
				return await removeOrderPayment(orderId, paymentId);
			} catch (e) {
				if (e instanceof ApiError && e.status === 404) return listOrderPayments(orderId);
				throw e;
			}
		})
			.catch((e: unknown) => {
				if (active && e instanceof ApiError && e.code === 'network') error = errorMessage(e);
				throw e;
			})
			.finally(() => removing.delete(paymentId));
		removing.set(paymentId, next);
		return next;
	}

	return {
		orderId,
		get payments() {
			return snapshot?.payments ?? [];
		},
		get paid() {
			return snapshot?.paid ?? 0;
		},
		get prepayment() {
			return snapshot?.prepayment ?? 0;
		},
		get loaded() {
			return snapshot !== null;
		},
		get loading() {
			return loading;
		},
		get error() {
			return error;
		},
		get adding() {
			return adding;
		},
		get verifying() {
			return verifying;
		},
		get notice() {
			return notice;
		},
		get revision() {
			return revision;
		},
		isRemoving: (paymentId) => removing.has(paymentId),
		load,
		add,
		remove,
		detach() {
			active = false;
		}
	};
}
