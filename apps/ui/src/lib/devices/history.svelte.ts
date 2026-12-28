import type { DeviceSummary } from '$api/DeviceSummary';
import type { DeviceListQuery } from '$api/DeviceListQuery';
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
	return createPagedList<{ id: number; device: DeviceSummary }, DeviceListQuery>(
		async (request, signal) => {
			const page = await listDevices({ ...request, limit }, signal);
			return {
				total: page.total,
				items: page.items.map((device) => ({ id: device.anchor_id, device }))
			};
		}
	);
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
