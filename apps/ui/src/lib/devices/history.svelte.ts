import type { DeviceSummary } from '$api/DeviceSummary';
import type { OrderEditor } from '#lib/orders/editor.svelte.js';
import { onSessionReset } from '#lib/app/session-reset.js';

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
