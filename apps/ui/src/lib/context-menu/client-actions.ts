import { goto } from '$app/navigation';
import { resolve } from '$app/paths';
import type { ClientListItem } from '$api/ClientListItem';
import { listOrders } from '#lib/api/orders.js';
import { app } from '#lib/app/context.svelte.js';
import { formatDate } from '#lib/format/date.js';
import { formatPhone } from '#lib/format/phone.js';
import { intake } from '#lib/intake/intake.svelte.js';
import { sessionGuard } from '#lib/orders/write-context.js';
import { phoneList } from './order-fields.js';
import { getMenuClient, phoneCommands } from './contacts.js';
import type { RowContext } from './types.js';

export function clientMenu(
	c: ClientListItem,
	actions: {
		open: () => unknown;
		devices: () => unknown;
		last: (id: number) => unknown;
		similar: () => unknown;
	}
): RowContext {
	const first = c.phones[0];
	const present = sessionGuard();
	return {
		section: 'clients',
		conditions: [
			...(first ? ['phone'] : []),
			...(c.orders_count ? ['orders'] : []),
			...(c.blacklisted ? ['blacklisted'] : [])
		],
		fields: {
			'клиент.фио': c.full_name,
			'клиент.телефон': first ? formatPhone(first.phone, first.country) : '',
			'клиент.телефоны': phoneList(c.phones),
			'клиент.номер': String(c.id),
			'клиент.источник': c.source,
			'клиент.чёрный_список': c.blacklisted ? 'Да' : 'Нет',
			'клиент.заказы': String(c.orders_count),
			'клиент.последний_заказ': c.last_order_at ? formatDate(c.last_order_at) : ''
		},
		lazy: ['клиент.адрес', 'клиент.заметка'],
		async loadFields(_, signal) {
			const client = await getMenuClient(c.id, signal);
			return { 'клиент.адрес': client.address ?? '', 'клиент.заметка': client.note ?? '' };
		},
		commands: {
			...phoneCommands(c.phones),
			open: { run: actions.open },
			orders: c.orders_count > 0 && { run: () => goto(resolve(`orders?client=${c.id}&chips=all`)) },
			last: c.orders_count > 0 && {
				run: async () => {
					const { items } = await listOrders({
						client_id: c.id,
						sort: 'received_at',
						descending: true,
						limit: 1
					});
					if (present() && items[0]) return actions.last(items[0].id);
				}
			},
			intake: app.can('orders_create') && { run: () => intake.open({ clientId: c.id }) },
			devices: c.orders_count > 0 && { run: actions.devices },
			similar: !!(c.full_name || first) && { run: actions.similar }
		}
	};
}
