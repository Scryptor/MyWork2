import type { CashBook } from '$api/CashBook';
import type { CashCommand } from '$api/CashCommand';
import type { CashFilter } from '$api/CashFilter';
import type { CashPosted } from '$api/CashPosted';
import { downloadBlob } from '#lib/platform/download.js';
import { ru } from '#lib/i18n/ru.js';
import { request, requestFile } from './client.js';

export const cashBook = (query: CashFilter, signal?: AbortSignal) =>
	request<CashBook>('GET', '/cash', { query, signal });
export async function postCash(body: CashCommand): Promise<CashPosted> {
	const result = await request<CashPosted>('POST', '/cash', { body });
	// Успешный HTTP-статус без номера операции не подтверждает запись.
	if (!Number.isSafeInteger(result?.id) || result.id <= 0) throw new Error(ru.api.failed);
	return result;
}
export async function downloadCash(query: CashFilter): Promise<void> {
	const file = await requestFile('/cash/xlsx', { query });
	downloadBlob(file.filename ?? 'cash.xlsx', file.blob);
}
