import { resolve } from '$app/paths';
import ClipboardList from '@lucide/svelte/icons/clipboard-list';
import ChartColumn from '@lucide/svelte/icons/chart-column';
import Users from '@lucide/svelte/icons/users';
import Warehouse from '@lucide/svelte/icons/warehouse';
import Tags from '@lucide/svelte/icons/tags';
import Wallet from '@lucide/svelte/icons/wallet';
import Wrench from '@lucide/svelte/icons/wrench';
import type { Permission } from '$api/Permission';
import { ru } from '#lib/i18n/ru.js';
import type { NavItem } from '#lib/ui/shell/nav.js';

type Section = NavItem & { href: string };

/** Одинаковые разделы и правила доступа для бокового меню и телефона. */
export function programSections(
	can: (p: Permission) => boolean,
	cash: boolean,
	labels = false
): Section[] {
	const items: Section[] = [
		{ id: 'orders', label: ru.app.orders, icon: Wrench, href: resolve('orders') }
	];
	if (can('clients_view') || can('orders_create'))
		items.push({ id: 'clients', label: ru.app.clients, icon: Users, href: resolve('clients') });
	if (can('stock_view'))
		items.push({ id: 'stock', label: ru.app.stock, icon: Warehouse, href: resolve('stock') });
	if (labels && (can('labels_print') || can('labels_manage')))
		items.push({ id: 'labels', label: ru.app.labels, icon: Tags, href: resolve('labels') });
	if (cash && can('cash_view'))
		items.push({ id: 'cash', label: ru.app.cash, icon: Wallet, href: resolve('cash') });
	if (can('reports_view'))
		items.push({
			id: 'reports',
			label: ru.app.reports,
			icon: ChartColumn,
			href: resolve('reports')
		});
	if (can('assignments_use'))
		items.push({
			id: 'assignments',
			label: ru.app.assignments,
			icon: ClipboardList,
			href: resolve('assignments')
		});
	return items;
}

export function savedViewHref(search: string) {
	return search ? resolve(`orders?${search}`) : resolve('orders');
}
