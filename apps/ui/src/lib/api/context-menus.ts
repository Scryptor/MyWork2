import type { ContextMenuPreferences } from '$api/ContextMenuPreferences';
import type { OrderStatusLink } from '$api/OrderStatusLink';
import { request } from './client.js';
export const getMenuPreferences = (signal?: AbortSignal) =>
	request<ContextMenuPreferences>('GET', '/me/context-menus', { signal });
export const putMenuPreferences = (body: ContextMenuPreferences) =>
	request<ContextMenuPreferences>('PUT', '/me/context-menus', { body });
export const getOrderStatusLink = (id: number, signal?: AbortSignal) =>
	request<OrderStatusLink>('GET', '/orders/' + id + '/status-link', { signal });

/** Без входа сервер не выдаёт личный профиль. Проверяем маршрут по описанию
 * локального API, не запрашивая ссылку ни одного из заказов. */
export async function localStatusLinksSupported(signal: AbortSignal): Promise<boolean> {
	type Schema = { paths?: Record<string, { get?: unknown }> };
	const schema = await request<Schema>('GET', '/openapi.json', { signal });
	return !!schema.paths?.['/api/v1/orders/{id}/status-link']?.get;
}
