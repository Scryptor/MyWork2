import type { AboutInfo } from '$api/AboutInfo';
import type { AppSettings } from '$api/AppSettings';
import type { DictionaryItem } from '$api/DictionaryItem';
import type { DictionaryItemPatch } from '$api/DictionaryItemPatch';
import type { CatalogUsage } from '$api/CatalogUsage';
import type { DictionaryKind } from '$api/DictionaryKind';
import type { DictionaryMerge } from '$api/DictionaryMerge';
import type { DictionaryRename } from '$api/DictionaryRename';
import type { DictionaryStockPreview } from '$api/DictionaryStockPreview';
import type { DictionaryValue } from '$api/DictionaryValue';
import type { NewStatus } from '$api/NewStatus';
import type { NextOrderNumber } from '$api/NextOrderNumber';
import type { RewriteResult } from '$api/RewriteResult';
import type { ServicePoint } from '$api/ServicePoint';
import type { ServicePointPatch } from '$api/ServicePointPatch';
import type { SettingsPatch } from '$api/SettingsPatch';
import type { Status } from '$api/Status';
import type { StatusPatch } from '$api/StatusPatch';
import { request } from './client.js';

/** The statuses; with `archived` also the hidden ones (the program keeps them all, see `readCatalogs`). */
export const listStatuses = (archived = false) =>
	request<Status[]>('GET', '/statuses', {
		query: archived ? { include_archived: true } : undefined
	});

export const listServicePoints = (archived = false) =>
	request<ServicePoint[]>('GET', '/service-points', {
		query: archived ? { include_archived: true } : undefined
	});

/** How many orders are in each status; unused statuses are absent. */
export const statusUsage = () => request<CatalogUsage[]>('GET', '/statuses/usage');

export const servicePointUsage = () => request<CatalogUsage[]>('GET', '/service-points/usage');

export const createStatus = (body: NewStatus) => request<Status>('POST', '/statuses', { body });

export const updateStatus = (id: number, patch: StatusPatch) =>
	request<Status>('PATCH', `/statuses/${id}`, { body: patch });

/**
 * The new order of ALL the statuses, archived ones included; `seenIds` — the order it was made from (the
 * server refuses with `stale` when another screen has changed it meanwhile).
 */
export const reorderStatuses = (orderedIds: number[], seenIds?: number[]) =>
	request<void>('PUT', '/statuses/order', {
		body: { ordered_ids: orderedIds, seen_ids: seenIds }
	});

export const createServicePoint = (name: string) =>
	request<ServicePoint>('POST', '/service-points', { body: { name } });

export const updateServicePoint = (id: number, patch: ServicePointPatch) =>
	request<ServicePoint>('PATCH', `/service-points/${id}`, { body: patch });

export const reorderServicePoints = (orderedIds: number[], seenIds?: number[]) =>
	request<void>('PUT', '/service-points/order', {
		body: { ordered_ids: orderedIds, seen_ids: seenIds }
	});

/** The values of a dictionary; with `archived` also the hidden ones (intake asks without it). */
export const listDictionary = (kind: DictionaryKind, archived = false) =>
	request<DictionaryItem[]>('GET', `/dictionaries/${kind}`, {
		query: archived ? { archived: true } : undefined
	});

/** How many orders (clients, for `client_source`) use each value; unused values are absent. */
export const dictionaryUsage = (kind: DictionaryKind) =>
	request<CatalogUsage[]>('GET', `/dictionaries/${kind}/usage`);

export const deleteDictionaryItem = (id: number) =>
	request<void>('DELETE', `/dictionary-items/${id}`);

/** The new order of ALL the values of the kind, archived ones included; `seenIds` as for the statuses. */
export const reorderDictionary = (kind: DictionaryKind, orderedIds: number[], seenIds?: number[]) =>
	request<void>('PUT', `/dictionaries/${kind}/order`, {
		body: { ordered_ids: orderedIds, seen_ids: seenIds }
	});

export const dictionaryStockPreview = (id: number, body: DictionaryValue) =>
	request<DictionaryStockPreview>('POST', `/dictionary-items/${id}/stock-preview`, { body });

export const renameDictionaryItem = (id: number, body: DictionaryRename) =>
	request<RewriteResult>('POST', `/dictionary-items/${id}/rename`, { body });

export const mergeDictionary = (kind: DictionaryKind, body: DictionaryMerge) =>
	request<RewriteResult>('POST', `/dictionaries/${kind}/merge`, { body });

export const addDictionaryItem = (kind: DictionaryKind, value: string) =>
	request<DictionaryItem>('POST', `/dictionaries/${kind}`, { body: { value } });

export const updateDictionaryItem = (id: number, patch: DictionaryItemPatch) =>
	request<DictionaryItem>('PATCH', `/dictionary-items/${id}`, { body: patch });

export const getSettings = () => request<AppSettings>('GET', '/settings');

export const updateSettings = (patch: SettingsPatch) =>
	request<AppSettings>('PATCH', '/settings', { body: patch });

export const getNextOrderNumber = () => request<NextOrderNumber>('GET', '/orders/next-number');

export const setNextOrderNumber = (next: number) =>
	request<void>('PUT', '/orders/next-number', { body: { next } });

export const getAbout = () => request<AboutInfo>('GET', '/about');
