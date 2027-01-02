import type { ContextMenuPreferences } from '$api/ContextMenuPreferences';
import type { OrderStatusLink } from '$api/OrderStatusLink';
import { request } from './client.js';
export const getMenuPreferences = (signal?: AbortSignal) =>
	request<ContextMenuPreferences>('GET', '/me/context-menus', { signal });
export const putMenuPreferences = (body: ContextMenuPreferences) =>
	request<ContextMenuPreferences>('PUT', '/me/context-menus', { body });
export const getOrderStatusLink = (id: number, signal?: AbortSignal) =>
	request<OrderStatusLink>('GET', '/orders/' + id + '/status-link', { signal });
