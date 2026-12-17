import type { CashBook } from '$api/CashBook';
import type { CashCommand } from '$api/CashCommand';
import type { CashFilter } from '$api/CashFilter';
import type { CashPosted } from '$api/CashPosted';
import { downloadBlob } from '#lib/platform/download.js';
import { request, requestFile } from './client.js';

export const cashBook = (query: CashFilter, signal?: AbortSignal) =>
	request<CashBook>('GET', '/cash', { query, signal });
export const postCash = (body: CashCommand) => request<CashPosted>('POST', '/cash', { body });
export async function downloadCash(query: CashFilter): Promise<void> {
	const file = await requestFile('/cash/xlsx', { query });
	downloadBlob(file.filename ?? 'cash.xlsx', file.blob);
}
