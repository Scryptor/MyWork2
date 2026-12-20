import type { Attachment } from '$api/Attachment';
import type { AuditPage } from '$api/AuditPage';
import type { HistoryQuery } from '$api/HistoryQuery';
import type { NewOrderPart } from '$api/NewOrderPart';
import type { NewStockItem } from '$api/NewStockItem';
import type { NewStockCategory } from '$api/NewStockCategory';
import type { StockBalanceUpdate } from '$api/StockBalanceUpdate';
import type { StockTransfer } from '$api/StockTransfer';
import type { StockPointAssignment } from '$api/StockPointAssignment';
import type { StockCategories } from '$api/StockCategories';
import type { StockCategory } from '$api/StockCategory';
import type { StockCategoryPatch } from '$api/StockCategoryPatch';
import type { StockDeviceValuesQuery } from '$api/StockDeviceValuesQuery';
import type { StockDistribution } from '$api/StockDistribution';
import type { StockDistributionRequest } from '$api/StockDistributionRequest';
import type { NewStockRack } from '$api/NewStockRack';
import type { OrderParts } from '$api/OrderParts';
import type { StockCellRef } from '$api/StockCellRef';
import type { StockItem } from '$api/StockItem';
import type { StockItemPatch } from '$api/StockItemPatch';
import type { StockListQuery } from '$api/StockListQuery';
import type { StockMove } from '$api/StockMove';
import type { StockOpenReturn } from '$api/StockOpenReturn';
import type { StockOperationCommand } from '$api/StockOperationCommand';
import type { StockOriginalText } from '$api/StockOriginalText';
import type { StockPage } from '$api/StockPage';
import type { StockPut } from '$api/StockPut';
import type { StockRack } from '$api/StockRack';
import type { StockRackPatch } from '$api/StockRackPatch';
import type { StockRackQuery } from '$api/StockRackQuery';
import type { StockSummary } from '$api/StockSummary';
import { ru } from '#lib/i18n/ru.js';
import { request, upload } from './client.js';

const categories = '/stock/categories';

export const stockCategories = (signal?: AbortSignal) =>
	request<StockCategories>('GET', categories, { signal });

export const createStockCategory = (body: NewStockCategory) =>
	request<StockCategory>('POST', categories, { body });

export const updateStockCategory = (id: number, version: number, body: StockCategoryPatch) =>
	request<StockCategory>('PATCH', `${categories}/${id}`, { query: { version }, body });

export const deleteStockCategory = (id: number, version: number) =>
	request<void>('DELETE', `${categories}/${id}`, { query: { version } });

export const stockDistribution = (signal?: AbortSignal) =>
	request<StockDistribution>('GET', `${categories}/distribution`, { signal });

export const distributeStock = (body: StockDistributionRequest) =>
	request<void>('POST', `${categories}/distribution`, { body });

export const stockDeviceValues = (q: StockDeviceValuesQuery, signal?: AbortSignal) =>
	request<string[]>('GET', '/stock/device-values', { query: q, signal });

export const listStock = (q: StockListQuery, signal?: AbortSignal) =>
	request<StockPage>('GET', '/stock', { query: q, signal });

/** The racks with their cells; the cells of a matching position are marked `found`. */
export const listStockRacks = (q: StockRackQuery, signal?: AbortSignal) =>
	request<StockRack[]>('GET', '/stock/racks', { query: q, signal });

/** Lays units from «Не разложено» into a cell; more than is unplaced is 422 `places_exceed`. */
export const putStock = (id: number, body: StockPut) =>
	request<StockItem>('POST', `/stock/${id}/places`, { body });

/** Moves units from one cell to another. */
export const moveStock = (id: number, body: StockMove) =>
	request<StockItem>('POST', `/stock/${id}/places/move`, { body });

/** Takes everything out of a cell back into «Не разложено». */
export const unplaceStock = (id: number, at: StockCellRef) =>
	request<StockItem>('DELETE', `/stock/${id}/places/${at.rack_id}/${at.shelf}/${at.cell}`);

/** How many positions are to be bought («Докупить»): the counter of the sidebar. */
export const stockSummary = () => request<StockSummary>('GET', '/stock/summary');

export const getStockItem = (id: number, signal?: AbortSignal) =>
	request<StockItem>('GET', `/stock/${id}`, { signal });

export async function postStockOperation(id: number, body: StockOperationCommand) {
	const item = await request<StockItem>('POST', `/stock/${id}/operations`, { body });
	// Даже при HTTP 200 обрыв до получения позиции оставляет результат оплаты под вопросом.
	if (item?.id !== id || !Number.isSafeInteger(item.version) || item.version <= body.version)
		throw new Error(ru.api.failed);
	return item;
}

export const stockReturns = (id: number, signal?: AbortSignal) =>
	request<StockOpenReturn[]>('GET', `/stock/${id}/returns`, { signal });

export const stockOriginalText = (id: number) =>
	request<StockOriginalText>('GET', `/stock/${id}/original`);

export const createStockItem = (n: NewStockItem) =>
	// Старый сервер отклоняет незнакомое поле. При создании без пар достаточно значений по умолчанию.
	request<StockItem>('POST', '/stock', {
		body: n.compatibility.length ? n : { ...n, compatibility: undefined }
	});

export const updateStockItem = (id: number, version: number, p: StockItemPatch) =>
	request<StockItem>('PATCH', `/stock/${id}`, { query: { version }, body: p });

/** Soft delete: the position leaves the list; the parts written off from it stay in their orders. */
export const deleteStockItem = (id: number, version: number) =>
	request<void>('DELETE', `/stock/${id}`, { query: { version } });

export const restoreStockItem = (id: number, version: number) =>
	request<StockItem>('POST', `/stock/${id}/restore`, { query: { version } });

export const stockItemHistory = (id: number, page?: HistoryQuery) =>
	request<AuditPage>('GET', `/stock/${id}/history`, { query: { ...page } });

export const listStockPhotos = (id: number) => request<Attachment[]>('GET', `/stock/${id}/photos`);

export const uploadStockPhoto = (id: number, file: File) =>
	upload<Attachment>(`/stock/${id}/photos`, file, { name: file.name });

/** The parts written off into an order and their sum (whoever may see the order). */
export const listOrderParts = (orderId: number) =>
	request<OrderParts>('GET', `/orders/${orderId}/parts`);

/** Writes a position off into an order; the same `request_key` writes off once (a repeat after a lost answer). */
export const addOrderPart = (orderId: number, n: NewOrderPart) =>
	request<OrderParts>('POST', `/orders/${orderId}/parts`, { body: n });

/** Gives a part back: the stock gets it back when the position is alive; 404 — the row is already gone. */
export const returnOrderPart = (orderId: number, partId: number) =>
	request<OrderParts>('DELETE', `/orders/${orderId}/parts/${partId}`);

/** A new rack at the end of the list. */
export const createStockRack = (body: NewStockRack) =>
	request<StockRack>('POST', '/stock/racks', { body });

/** Only the changed fields; cells that fall out of a smaller grid must be empty (else 409). */
export const updateStockRack = (id: number, patch: StockRackPatch) =>
	request<StockRack>('PATCH', `/stock/racks/${id}`, { body: patch });

/** Deletes an empty rack for good; a rack with parts in its cells is 409. */
export const deleteStockRack = (id: number) => request<void>('DELETE', `/stock/racks/${id}`);

/** The new order of all racks; `seenIds` is the order the screen saw (a changed one is refused). */
export const reorderStockRacks = (orderedIds: number[], seenIds?: number[]) =>
	request<void>('PUT', '/stock/racks/order', {
		body: { ordered_ids: orderedIds, seen_ids: seenIds }
	});

export const saveStockBalance = (id: number, body: StockBalanceUpdate) =>
	request<StockItem>('PUT', `/stock/${id}/balance`, { body });

export const transferStock = (id: number, body: StockTransfer) =>
	request<StockItem>('POST', `/stock/${id}/transfer`, { body });

export const assignStockPoint = (body: StockPointAssignment) =>
	request<void>('POST', '/stock/assign-point', { body });
