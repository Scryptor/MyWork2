import type { MasterUser } from '$api/MasterUser';
import type { OrderListItem } from '$api/OrderListItem';
import type { OrderPatch } from '$api/OrderPatch';
import { goto } from '$app/navigation';
import { resolve } from '$app/paths';
import { app } from '#lib/app/context.svelte.js';
import { errorMessage } from '#lib/api/client.js';
import { deviceHistory } from '#lib/api/devices.js';
import { updateOrder } from '#lib/api/orders.js';
import { clientHref } from '#lib/clients/view.js';
import { deviceWindow } from '#lib/devices/history.svelte.js';
import { intake } from '#lib/intake/intake.svelte.js';
import { emitOrderChanged } from '#lib/orders/events.js';
import { orderPanel, type PanelAction } from '#lib/orders/panel.svelte.js';
import { defaultView, viewToSearch, type OrdersView } from '#lib/orders/view.js';
import { sessionGuard } from '#lib/orders/write-context.js';
import { documentName, menuDocuments, shortcutKind } from '#lib/print/print.svelte.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { statusLinksSupported } from './preferences.svelte.js';
import { orderPhoneCommands } from './contacts.js';
import { orderActions } from './order-actions.js';
import { orderFields } from './order-fields.js';
import { textEntry } from './templates.js';
import type { RowContext, MenuCommand } from './types.js';

function filterBy(o: OrderListItem, column?: string): MenuCommand | undefined {
	const filter = (label: string, changes: Partial<OrdersView>) => ({
		label,
		run: () =>
			goto(resolve(`orders?${viewToSearch({ ...defaultView(), chips: ['all'], ...changes })}`))
	});
	switch (column) {
		case 'client':
		case 'phone':
			return filter('Все заказы этого клиента', { clientId: o.client_id });
		case 'device':
		case 'model':
			if (o.model.trim() && o.model !== '-')
				return filter('Поиск по названию модели', {
					query: o.model,
					filters: o.brand ? { brand: o.brand } : {}
				});
			break;
		case 'brand':
			if (o.brand) return filter('Заказы этого бренда', { filters: { brand: o.brand } });
			break;
		case 'type':
			if (o.device_type)
				return filter('Заказы с этим типом устройства', { filters: { deviceType: o.device_type } });
			break;
		case 'master':
			return filter(o.master ? 'Заказы этого мастера' : 'Заказы без мастера', {
				filters: o.master_user_id
					? { masterId: o.master_user_id }
					: o.master
						? { master: o.master }
						: { withoutMaster: true }
			});
		case 'status':
			return filter('Заказы с этим статусом', { chips: [String(o.status_id)] });
	}
}
interface Options {
	masters: MasterUser[];
	pointName: (id: number) => string;
	neighbors: () => number[];
	refresh: () => void;
	locked: () => boolean;
}

export function orderMenu(
	o: OrderListItem,
	column: string | undefined,
	options: Options
): RowContext {
	const fromSession = sessionGuard();
	const focus = (action?: PanelAction) =>
		orderPanel.open(o.id, {
			neighbors: options.neighbors,
			action: action?.kind === 'status' ? { ...action, version: o.version } : action
		});
	const patch = async (change: OrderPatch) => {
		if (options.locked() || !fromSession()) return;
		try {
			const saved = await updateOrder(o.id, o.version, change);
			if (fromSession()) emitOrderChanged(saved);
		} catch (e) {
			if (!fromSession()) return;
			options.refresh();
			toast.show({ message: errorMessage(e), tone: 'danger' });
		}
	};
	const { permissions, user_id: userId } = app.me;
	const { commands, conditions } = orderActions(o, {
		permissions,
		userId,
		masters: options.masters,
		statuses: app.statuses,
		focus,
		patch
	});
	const data = orderFields(o, {
		permissions,
		statusLinks: statusLinksSupported(),
		pointName: options.pointName,
		firm: app.settings,
		status: app.statusById(o.status_id)?.name ?? ''
	});
	const canIntake = app.can('orders_create');
	const canVisit = app.can('clients_view') || canIntake;
	const issued = conditions.includes('issued');
	const buyout = o.settlement?.kind === 'buyout';
	const documents = menuDocuments(o.issued_at !== null || !!o.details?.warranty_state, buyout);
	return {
		section: 'orders',
		valid: fromSession,
		conditions,
		...data,
		commands: {
			...commands,
			...(o.client_phone.trim() ? orderPhoneCommands(o.client_id) : {}),
			open: { run: () => focus() },
			card: {
				async run() {
					if ((await orderPanel.close()) && fromSession()) await goto(resolve(`orders/${o.id}`));
				}
			},
			related: filterBy(o, column),
			client: canVisit && { run: () => goto(resolve(clientHref(o.client_id))) },
			orders: { run: () => goto(resolve(`orders?client=${o.client_id}&chips=all`)) },
			devices: canVisit && { run: () => goto(resolve(`clients?client=${o.client_id}&devices=1`)) },
			intake: canIntake && { run: () => intake.open({ clientId: o.client_id }) },
			history: { run: () => deviceWindow.open({ id: o.id, clientId: o.client_id }) },
			again: canIntake &&
				issued && {
					async loadChoices(signal, valid) {
						const result = await deviceHistory(o.id, { client_id: o.client_id }, signal);
						if (valid() && options.neighbors().includes(o.id))
							intake.open({ clientId: o.client_id, device: result.device });
						return undefined;
					}
				},
			statusLink: data.lazy.includes('заказ.ссылка_статуса') && {
				copy: textEntry('Ссылка на статус', '{заказ.ссылка_статуса}')
			},
			print: {
				children: [
					{
						label: 'Предпросмотр…',
						run: () => focus({ kind: 'preview', document: shortcutKind(issued && !buyout) })
					},
					{ separator: true },
					...documents.map((document) => ({
						label: documentName(document),
						run: () => focus({ kind: 'print', document })
					})),
					{ separator: true },
					{
						label: 'Сохранить PDF',
						children: documents.map((document) => ({
							label: documentName(document),
							run: () => focus({ kind: 'pdf', document })
						}))
					}
				]
			}
		}
	};
}
