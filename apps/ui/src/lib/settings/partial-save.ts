import { ApiError } from '#lib/api/client.js';
import type { Autosave } from '#lib/orders/autosave.js';

/** Сервер принимает весь PATCH целиком. После отказа проверяемой части отправляем остальные поля. */
export async function saveWithoutRejected<T extends object>(
	patch: Partial<T>,
	{
		send,
		rejected,
		queue,
		dropRejected,
		together = []
	}: {
		send(p: Partial<T>): Promise<void>;
		rejected(e: ApiError): (keyof T)[];
		queue: Pick<Autosave<T>, 'pending' | 'discard'>;
		dropRejected: boolean;
		/** Поля составного значения нельзя повторять или убирать из очереди по одному. */
		together?: readonly (readonly (keyof T)[])[];
	}
): Promise<void> {
	try {
		await send(patch);
	} catch (e) {
		if (!(e instanceof ApiError) || e.code !== 'validation' || !e.body?.fields.length) throw e;
		const bad = rejected(e);
		const rest = { ...patch };
		for (const f of bad) delete rest[f];
		// После «Выйти без сохранения» поля больше не принадлежат очереди.
		const pending = queue.pending;
		for (const f of Object.keys(rest) as (keyof T)[]) {
			if (!Object.hasOwn(pending, f)) delete rest[f];
		}
		for (const group of together) {
			if (group.some((f) => !Object.hasOwn(rest, f))) {
				for (const f of group) delete rest[f];
			}
		}
		const remaining = Object.keys(rest) as (keyof T)[];
		if (remaining.length === Object.keys(patch).length) throw e;
		// В ответе нет правок, внесённых во время первого запроса или повтора.
		const discardUnchanged = (fields: (keyof T)[]) => {
			const current = queue.pending;
			const unchanged = new Set(fields.filter((f) => Object.is(current[f], patch[f])));
			for (const group of together) {
				if (group.some((f) => !unchanged.has(f))) {
					for (const f of group) unchanged.delete(f);
				}
			}
			queue.discard(...unchanged);
		};
		if (dropRejected) discardUnchanged(bad);
		if (remaining.length) {
			await send(rest);
			discardUnchanged(remaining);
		}
		throw e;
	}
}
