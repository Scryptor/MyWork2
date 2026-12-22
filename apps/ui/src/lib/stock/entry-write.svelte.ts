import type { StockEntryCommand } from '$api/StockEntryCommand';
import { ApiError } from '#lib/api/client.js';
import { createStockItem } from '#lib/api/stock.js';
import { createStockEntry } from '#lib/api/stock-catalog.js';
import { app } from '#lib/app/context.svelte.js';
import { newDraftKey } from '#lib/intake/draft.js';
import { sessionGuard, uncertainWrite } from '#lib/orders/write-context.js';

type Attempt = { command: StockEntryCommand; again: boolean };

/** Одна открытая форма. Неизвестный исход разрешаем только повтором того же запроса. */
export function createEntryWrite() {
	const sameSession = sessionGuard();
	const catalog = app.stockCatalogSupported;
	const purchases = app.stockEntryPurchaseSupported;
	let disposed = false;
	let busy = $state(false);
	let pending = $state.raw<Attempt | null>(null);

	function dispose() {
		disposed = true;
		pending = null;
	}

	function active() {
		if (disposed) return false;
		if (sameSession()) return true;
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
			// Старый маршрут получает только item и иначе молча потеряет оплату.
			if (cmd.purchase && (!catalog || !purchases))
				throw new Error('Обновите сервер для учёта закупки в кассе.');
			return send({ command: { ...$state.snapshot(cmd), request_key: newDraftKey() }, again });
		},
		async retry() {
			if (busy || !active() || !pending) return;
			return send(pending);
		}
	};
}
