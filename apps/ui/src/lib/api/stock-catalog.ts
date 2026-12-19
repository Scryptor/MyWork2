import type { StockEntryCommand } from '$api/StockEntryCommand';
import type { StockEntryResult } from '$api/StockEntryResult';
import type { StockLoadBatch } from '$api/StockLoadBatch';
import type { StockLoadInput } from '$api/StockLoadInput';
import type { StockLoadPreview } from '$api/StockLoadPreview';
import type { StockLoadResult } from '$api/StockLoadResult';
import type { StockOffer } from '$api/StockOffer';
import type { StockOfferLink } from '$api/StockOfferLink';
import type { StockOfferPage } from '$api/StockOfferPage';
import type { StockOfferPatch } from '$api/StockOfferPatch';
import type { StockOfferQuery } from '$api/StockOfferQuery';
import type { StockSourceOptions } from '$api/StockSourceOptions';
import type { StockSourceTable } from '$api/StockSourceTable';
import { request, upload } from '#lib/api/client.js';
import { ru } from '#lib/i18n/ru.js';

const catalog = '/stock/catalog';
const load = '/stock/load';

export const listStockOffers = (body: StockOfferQuery, signal?: AbortSignal) =>
	request<StockOfferPage>('POST', `${catalog}/search`, { body, signal });

export const stockSuppliers = (signal?: AbortSignal) =>
	request<string[]>('GET', `${catalog}/suppliers`, { signal });

export const updateStockOffer = (id: number, version: number, body: StockOfferPatch) =>
	request<StockOffer>('PATCH', `${catalog}/${id}`, { query: { version }, body });

export const setStockOfferLink = (id: number, body: StockOfferLink) =>
	request<StockOffer>('PUT', `${catalog}/${id}/link`, { body });

function validId(id: number | null): boolean {
	return id !== null && Number.isSafeInteger(id) && id > 0;
}

export async function createStockEntry(body: StockEntryCommand) {
	const result = await request<StockEntryResult>('POST', '/stock/entries', { body });
	if (!validId(result?.id)) throw new Error(ru.api.failed);
	return result;
}

/** Имя файла и дополнительные поля формы не должны попадать в адрес или журнал запроса. */
export function readStockSource(
	options: StockSourceOptions,
	source: Blob | string,
	signal?: AbortSignal
) {
	const { format, sheet, sheets_only, encoding, delimiter } = options;
	const query = { format, sheet, sheets_only, encoding, delimiter };
	return upload<StockSourceTable>(
		`${load}/read`,
		new Blob([source]),
		query,
		'POST',
		undefined,
		signal
	);
}

export const previewStockLoad = (body: StockLoadInput, signal?: AbortSignal) =>
	request<StockLoadPreview>('POST', `${load}/preview`, { body, signal });

export async function applyStockLoad(body: StockLoadBatch) {
	const result = await request<StockLoadResult>('POST', `${load}/apply`, { body });
	// До получения итога каждой выбранной строки результат части остаётся неизвестным.
	if (
		result?.summary?.selected !== body.rows.length ||
		!Array.isArray(result.rows) ||
		result.rows.length !== body.rows.length ||
		result.rows.some(
			(row, index) =>
				row?.source_row !== body.rows[index]?.row.source_row ||
				(row.item_id === null && row.offer_id === null) ||
				(row.item_id !== null && !validId(row.item_id)) ||
				(row.offer_id !== null && !validId(row.offer_id))
		)
	)
		throw new Error(ru.api.failed);
	return result;
}
