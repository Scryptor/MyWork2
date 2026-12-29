import type { Permission } from '$api/Permission';
import { ru } from '#lib/i18n/ru.js';

export interface PermissionGroup {
	id: keyof typeof ru.roles.groups;
	label: string;
	permissions: readonly Permission[];
}

/** The rights of a role as checkboxes, in groups; every right of `Permission` is in exactly one. */
export const PERMISSION_GROUPS: readonly PermissionGroup[] = [
	{
		id: 'orders',
		label: ru.roles.groups.orders,
		permissions: [
			'orders_create',
			'orders_edit',
			'orders_delete',
			'order_dates_edit',
			'order_master_assign',
			'cash'
		]
	},
	{
		id: 'clients',
		label: ru.roles.groups.clients,
		permissions: [
			'clients_view',
			'clients_create',
			'clients_edit',
			'clients_delete',
			'clients_merge'
		]
	},
	{
		id: 'stock',
		label: ru.roles.groups.stock,
		permissions: ['stock_view', 'stock_create', 'stock_edit', 'stock_delete']
	},
	{ id: 'labels', label: ru.roles.groups.labels, permissions: ['labels_print', 'labels_manage'] },
	{ id: 'assignments', label: ru.roles.groups.assignments, permissions: ['assignments_use'] },
	{ id: 'reports', label: ru.roles.groups.reports, permissions: ['reports_view', 'data_export'] },
	{ id: 'cash', label: ru.roles.groups.cash, permissions: ['cash_view', 'cash_manage'] },
	{
		id: 'settings',
		label: ru.roles.groups.settings,
		permissions: ['settings_manage', 'users_manage', 'audit_view']
	}
];

const order = PERMISSION_GROUPS.flatMap((group) => group.permissions);

/** Сервер заменяет весь набор, в том числе права из более новой версии. */
export function withPermission(
	current: readonly Permission[],
	permission: Permission,
	on: boolean
): Permission[] {
	const next = new Set(current);
	if (on) next.add(permission);
	else next.delete(permission);
	const known = order.filter((item) => next.delete(item));
	return [...known, ...next];
}
