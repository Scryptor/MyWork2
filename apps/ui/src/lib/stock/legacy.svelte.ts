import { legacyStockState } from '#lib/api/import.js';

/** Подтверждение закрытия переноса действует только для конкретного импорта MyWork 2.
 * Учитываем последний запрос, при обрыве связи оставляем последнее известное состояние.
 */
export function createLegacyStock() {
	let pendingId = $state<number | null>(null);
	let seq = 0;
	return {
		get pending(): boolean {
			return pendingId !== null;
		},
		get pendingId() {
			return pendingId;
		},
		async refresh(): Promise<void> {
			const mine = ++seq;
			try {
				const state = await legacyStockState();
				if (mine === seq) pendingId = state.available ? state.import_id : null;
			} catch {
				// Повторная проверка выполняется на сервере при создании позиции.
			}
		}
	};
}
