import { legacyCashReview } from '#lib/api/cash.js';
import { readStorage, writeStorage } from '#lib/design/storage.js';
import { status } from '#lib/platform/network.js';
import { isTauri } from '#lib/platform/tauri.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { app } from './context.svelte.js';

export function cashNoticeRecipient(): string | null {
	if (!app.legacyCashReviewSupported || !app.can('cash_view') || !app.can('cash_manage'))
		return null;
	return JSON.stringify([app.server.vps_id, app.me.user_id]);
}

/** При входе через отчёт ждём выхода из импорта. В самой кассе есть блок сверки. */
export function createCashNoticeCheck() {
	let checkedRecipient: string | null = null;
	return (recipient: string | null, section: 'import' | 'cash' | 'other') => {
		if (section === 'import' || checkedRecipient === recipient) return false;
		checkedRecipient = recipient;
		return section === 'other' && recipient !== null;
	};
}

/** В браузере хранилище раздельное по адресам. В программе оно общее для всех мастерских. */
async function workshop() {
	if (!isTauri()) return location.origin;
	const network = await status();
	return network.mode === 'client' ? network.address : 'local';
}

export async function showLegacyCashNotice(
	recipient: string | null,
	signal: AbortSignal,
	open: (path: 'cash?p=all') => void
) {
	if (recipient === null) return;
	try {
		const review = await legacyCashReview({ limit: 1 }, signal);
		if (signal.aborted || review.import_id === null || !review.points.some((p) => p.pending))
			return;
		const key =
			'mw.legacyCashNotice.' +
			JSON.stringify([await workshop(), recipient, review.import_id, review.imported_at]);
		if (signal.aborted || recipient !== cashNoticeRecipient() || readStorage(key)) return;
		const id = toast.show({
			message: 'В остаток кассы вошли предоплаты из MyWork 2. Сверьте сумму по точкам.',
			action: { label: 'Открыть кассу', run: () => open('cash?p=all') },
			duration: 12000
		});
		writeStorage(key, '1');
		signal.addEventListener('abort', () => toast.dismiss(id), { once: true });
	} catch {
		// Фоновый запрос не мешает входу. В кассе сверка загружается отдельно.
	}
}
