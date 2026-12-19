import type { StockEntryCommand } from '$api/StockEntryCommand';
import { ApiError, currentSessionToken } from '#lib/api/client.js';
import { getToken, sessionUserId } from '#lib/api/session.js';
import { createStockItem } from '#lib/api/stock.js';
import { createStockEntry } from '#lib/api/stock-catalog.js';
import { app } from '#lib/app/context.svelte.js';
import { sessionEpoch } from '#lib/app/session-reset.js';
import { newDraftKey } from '#lib/intake/draft.js';
import { uncertainWrite } from '#lib/orders/write-context.js';

type Attempt = { command: StockEntryCommand; again: boolean };

/** Одна открытая форма. Неизвестный исход разрешаем только повтором того же запроса. */
export function createEntryWrite() {
	const epoch = sessionEpoch();
	const token = getToken();
	const author = sessionUserId();
	const catalog = app.stockCatalogSupported;
	let disposed = false;
	let busy = $state(false);
	let pending = $state.raw<Attempt | null>(null);

	function dispose() {
		disposed = true;
		pending = null;
	}

	function active() {
		if (disposed) return false;
		if (sessionEpoch() === epoch) {
			try {
				const current = currentSessionToken();
				if (current === token || (author !== null && sessionUserId() === author)) return true;
			} catch {
				// При смене пользователя клиент уже закрывает старый сеанс.
			}
		}
		dispose();
		return false;
	}

	async function send(attempt: Attempt) {
		const { command, again } = attempt;
		busy = true;
		try {
			const result = catalog
				? await createStockEntry(command)
				: await createStockItem(command.item);
			if (!active()) return;
			pending = null;
			return { result: { id: result.id }, item: command.item, again };
		} catch (error) {
			if (!active()) return;
			// Запрет доступа при повторе не доказывает, что первая отправка не сработала.
			const refused = error instanceof ApiError && error.code === 'validation';
			pending = catalog && (uncertainWrite(error) || (pending && !refused)) ? attempt : null;
			throw error;
		} finally {
			busy = false;
		}
	}

	return {
		get busy() {
			return busy;
		},
		get uncertain() {
			return pending !== null;
		},
		active,
		dispose,
		async submit(cmd: Omit<StockEntryCommand, 'request_key'>, again: boolean) {
			if (busy || pending || !active()) return;
			return send({ command: { ...$state.snapshot(cmd), request_key: newDraftKey() }, again });
		},
		async retry() {
			if (busy || !active() || !pending) return;
			return send(pending);
		}
	};
}
