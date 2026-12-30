import type { CashBook } from '$api/CashBook';
import type { CashCommand } from '$api/CashCommand';
import type { CashFilter } from '$api/CashFilter';
import type { CashOpening } from '$api/CashOpening';
import type { CashOpeningQuery } from '$api/CashOpeningQuery';
import type { LegacyCashDecision } from '$api/LegacyCashDecision';
import type { LegacyCashQuery } from '$api/LegacyCashQuery';
import type { LegacyCashReview } from '$api/LegacyCashReview';
import type { WarrantyRefund } from '$api/WarrantyRefund';
import type { CashPosted } from '$api/CashPosted';
import { downloadExcel } from '#lib/platform/excel.js';
import { ru } from '#lib/i18n/ru.js';
import { request, requestFile } from './client.js';

export const cashBook = (query: CashFilter, signal?: AbortSignal) =>
	request<CashBook>('GET', '/cash', { query, signal });
export const cashOpening = (query: CashOpeningQuery, signal?: AbortSignal) =>
	request<CashOpening>('GET', '/cash/opening', { query, signal });
export const legacyCashReview = (query: LegacyCashQuery, signal?: AbortSignal) =>
	request<LegacyCashReview>('GET', '/cash/legacy-review', { query, signal });
export const resolveLegacyCash = (body: LegacyCashDecision) =>
	request<LegacyCashReview>('POST', '/cash/legacy-review', { body });
export const warrantyRefund = (id: number, signal?: AbortSignal) =>
	request<WarrantyRefund>('GET', `/cash/warranty-refund/${id}`, { signal });
export async function postCash(body: CashCommand): Promise<CashPosted> {
	const result = await request<CashPosted>('POST', '/cash', { body });
	// Успешный HTTP-статус без номера операции не подтверждает запись.
	if (!Number.isSafeInteger(result?.id) || result.id <= 0) throw new Error(ru.api.failed);
	return result;
}
export async function downloadCash(query: CashFilter): Promise<void> {
	await downloadExcel('cash.xlsx', () => requestFile('/cash/xlsx', { query }));
}
