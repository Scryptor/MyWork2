import type { DeviceSummary } from '$api/DeviceSummary';
import type { DeviceListQuery } from '$api/DeviceListQuery';
import { ApiError, errorReason } from '#lib/api/client.js';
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

function hasDuplicates<T>(keys: T[]): boolean {
	return new Set(keys).size !== keys.length;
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
		},
		(page, previous) => {
			// После удаления заказа тот же аппарат может вернуться с другим anchor_id.
			// При перестановке без изменения итога повторяется сама привязка.
			const rows = [...(previous?.items ?? []), ...page.items];
			const changed =
				(previous && (previous.total !== page.total || !page.items.length)) ||
				hasDuplicates(rows.map((r) => r.id)) ||
				hasDuplicates(rows.map((r) => r.device.id));
			return changed ? new ApiError(409, 'conflict', ru.devices.listChanged, null) : null;
		}
	);
	return {
		get rows() {
			return pages.rows;
		},
		get total() {
			return pages.total;
		},
		get error() {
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
