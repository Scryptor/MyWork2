import type { DeviceSummary } from '$api/DeviceSummary';
import type { DeviceListQuery } from '$api/DeviceListQuery';
import { errorReason } from '#lib/api/client.js';
import { listDevices } from '#lib/api/devices.js';
import { createPagedList } from '#lib/app/paged-list.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import type { OrderEditor } from '#lib/orders/editor.svelte.js';
import { onSessionReset } from '#lib/app/session-reset.js';

export function deviceSerial(d: DeviceSummary): string {
	return d.serial && d.serial_kind
		? `${ru.devices.serialKinds[d.serial_kind]} ${d.serial}`
		: d.serial;
}

/** У аппарата строковый ключ, а у строки списка — номер доступного заказа. */
export function devicePages(limit: number) {
	const pages = createPagedList<{ id: number; device: DeviceSummary }, DeviceListQuery>(
		async (request, signal) => {
			const page = await listDevices({ ...request, limit }, signal);
			return {
				total: page.total,
				items: page.items.map((device) => ({ id: device.anchor_id, device }))
			};
		}
	);
	// После удаления последнего заказа тот же аппарат может попасть на другую страницу
	// с другим anchor_id. Показывать любую из двух версий до обновления небезопасно.
	const moved = $derived.by(() => {
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- временное множество для сравнения, в состояние попадает только результат
		const ids = new Set(pages.rows.map((row) => row.device.id));
		return ids.size !== pages.rows.length;
	});
	return {
		get rows() {
			return moved ? [] : pages.rows;
		},
		get total() {
			return moved ? 0 : pages.total;
		},
		get error() {
			if (moved && !pages.loading) return ru.devices.listChanged;
			return pages.error && errorReason(pages.error);
		},
		get loading() {
			return pages.loading;
		},
		load: pages.load,
		loadMore: pages.loadMore,
		dispose: pages.dispose
	};
}

export interface HistorySource {
	id: number;
	/** Отсутствует в общем поиске. Ноль в форме нового клиента. */
	clientId?: number;
	editor?: OrderEditor;
	viewOnly?: boolean;
	onpick?: (device: DeviceSummary) => void;
	onopen?: (id: number) => void;
}

class DeviceHistoryWindow {
	source = $state.raw<HistorySource | null>(null);
	open(source: HistorySource) {
		this.source = source;
	}
	close() {
		this.source = null;
	}
}
export const deviceWindow = new DeviceHistoryWindow();
onSessionReset(() => deviceWindow.close());
