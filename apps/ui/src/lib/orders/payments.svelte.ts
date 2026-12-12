import { SvelteMap } from 'svelte/reactivity';
import type { NewOrderPayment } from '$api/NewOrderPayment';
import type { OrderPayment } from '$api/OrderPayment';
import type { OrderPayments } from '$api/OrderPayments';
import { ApiError, errorMessage } from '#lib/api/client.js';
import { addOrderPayment, listOrderPayments, removeOrderPayment } from '#lib/api/orders.js';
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

export function createOrderPayments(orderId: number): OrderPaymentsState {
	let snapshot = $state.raw<OrderPayments | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let adding = $state(false);
	let revision = $state(0);
	let active = true;
	let sequence = 0;
	let pendingAdd: Promise<void> | null = null;
	let lost: NewOrderPayment | null = null;
	const removing = new SvelteMap<number, Promise<void>>();
	let writes = Promise.resolve();

	function accept(answer: OrderPayments) {
		if (
			!Array.isArray(answer?.payments) ||
			typeof answer.paid !== 'number' ||
			typeof answer.prepayment !== 'number'
		) {
			throw new Error(ru.api.failed);
		}
		snapshot = answer;
		error = null;
		loading = false;
		emitOrderPaid(orderId, { paid: answer.paid, prepayment: answer.prepayment });
	}

	async function load() {
		const mine = ++sequence;
		loading = true;
		try {
			const answer = await listOrderPayments(orderId);
			if (active && mine === sequence) accept(answer);
		} catch (e) {
			if (active && mine === sequence) error = errorMessage(e);
		} finally {
			if (active && mine === sequence) loading = false;
		}
	}

	// Ответ записи содержит все платежи. Последовательные записи сохраняют порядок этих ответов.
	function write(operation: () => Promise<OrderPayments>) {
		const next = writes.then(async () => {
			const answer = await operation();
			if (!active) return;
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
		lost = null;
		adding = true;
		pendingAdd = write(() => addOrderPayment(orderId, payment))
			.catch((e: unknown) => {
				// После обрыва ответа или ошибки сервера платёж уже мог сохраниться.
				if (!(e instanceof ApiError) || !e.status || e.status === 408 || e.status >= 500) {
					lost = payment;
					if (active) error = errorMessage(e);
				}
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
