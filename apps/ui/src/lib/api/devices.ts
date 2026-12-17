import type { DeviceListQuery } from '$api/DeviceListQuery';
import type { DevicePage } from '$api/DevicePage';
import type { DeviceHistory } from '$api/DeviceHistory';
import type { DeviceHistoryQuery } from '$api/DeviceHistoryQuery';
import type { DeviceChange } from '$api/DeviceChange';
import type { WarrantyDecision } from '$api/WarrantyDecision';
import type { Order } from '$api/Order';
import type { TacQuery } from '$api/TacQuery';
import type { TacResult } from '$api/TacResult';
import { request } from './client.js';

export const lookupTac = (tac: string, signal?: AbortSignal) =>
	request<TacResult>('POST', '/devices/tac-lookup', { body: { tac } satisfies TacQuery, signal });

export const listDevices = (query: DeviceListQuery, signal?: AbortSignal) =>
	request<DevicePage>('GET', '/devices', { query, signal });

export const deviceHistory = (id: number, query: DeviceHistoryQuery = {}, signal?: AbortSignal) =>
	request<DeviceHistory>('GET', `/orders/${id}/device`, { query, signal });

export const changeDevice = (id: number, version: number, body: DeviceChange) =>
	request<Order>('POST', `/orders/${id}/device`, { query: { version }, body });

export const decideWarranty = (id: number, version: number, body: WarrantyDecision) =>
	request<Order>('POST', `/orders/${id}/warranty-decision`, { query: { version }, body });
