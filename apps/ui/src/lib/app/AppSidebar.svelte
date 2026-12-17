<!-- Sidebar of the program (spec 5.1, 6.1): «Заказы», «Клиенты», «Склад», «Отчёты», «Требуют внимания», «Мои виды». Sections
     that have no screen yet come with their plans. -->
<script lang="ts" module>
	import CalendarClock from '@lucide/svelte/icons/calendar-clock';
	import Clock from '@lucide/svelte/icons/clock';
	import Package from '@lucide/svelte/icons/package';
	import PhoneCall from '@lucide/svelte/icons/phone-call';
	import type { Component } from 'svelte';
	import type { AttentionKey } from './summary.svelte.js';

	/** Icons of «Требуют внимания»: the sidebar and the commands of Ctrl K. */
	export const ATTENTION_ICONS: Record<AttentionKey, Component> = {
		call: PhoneCall,
		parts: Package,
		longDiagnostics: Clock,
		longReady: CalendarClock
	};
</script>

<script lang="ts">
	import ClipboardList from '@lucide/svelte/icons/clipboard-list';
	import Bookmark from '@lucide/svelte/icons/bookmark';
	import ChartColumn from '@lucide/svelte/icons/chart-column';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import Settings from '@lucide/svelte/icons/settings';
	import Users from '@lucide/svelte/icons/users';
	import Warehouse from '@lucide/svelte/icons/warehouse';
	import Wallet from '@lucide/svelte/icons/wallet';
	import Wrench from '@lucide/svelte/icons/wrench';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { ru } from '#lib/i18n/ru.js';
	import { savedViews } from '#lib/orders/saved-views.svelte.js';
	import { updates } from '#lib/settings/updates.svelte.js';
	import { viewFromSearch, viewToSearch } from '#lib/orders/view.js';
	import { stockCount } from '#lib/stock/summary.svelte.js';
	import type { NavItem, NavSection } from '#lib/ui/shell/nav.js';
	import SidebarNav from '#lib/ui/shell/SidebarNav.svelte';
	import { app } from './context.svelte.js';
	import { ATTENTION_KEYS, attentionCounts, inWorkCount, summary } from './summary.svelte.js';

	const ORDERS = resolve('orders');
	const CLIENTS = resolve('clients');
	const STOCK = resolve('stock');
	const REPORTS = resolve('reports');
	const CASH = resolve('cash');
	const SETTINGS = resolve('settings');
	const ASSIGNMENTS = resolve('assignments');

	// «Мои виды»: views of the orders list saved on this device (the «Фильтры ▾» menu saves them).
	const views = $derived<NavItem[]>(
		savedViews.list.map((v, i) => ({
			id: `view:${i}`,
			label: v.name,
			icon: Bookmark,
			href: v.search ? resolve(`orders?${v.search}`) : ORDERS,
			remove: { label: ru.orders.removeView, onclick: () => savedViews.remove(i) }
		}))
	);

	const counts = $derived(attentionCounts(summary.current));
	const diagnosticsDays = $derived(summary.diagnosticsDays);
	const attentionItems = $derived<NavItem[]>(
		counts === null
			? []
			: ATTENTION_KEYS.filter((k) => counts[k] > 0).map((k) => ({
					id: `attention:${k}`,
					label:
						k === 'longDiagnostics'
							? ru.app.diagnosticsLimit(diagnosticsDays)
							: ru.app.attentionItems[k],
					icon: ATTENTION_ICONS[k],
					href: resolve(`orders?attention=${k}`),
					count: counts[k],
					attention: true
				}))
	);
	const allClear: NavItem = {
		id: 'attention:none',
		label: ru.app.allClear,
		icon: CircleCheck,
		href: ORDERS
	};

	// «Клиенты» needs the right to see the list (the server's rule for `GET /clients`).
	const canSeeClients = $derived(app.can('clients_view') || app.can('orders_create'));

	// «Склад» needs the right to see the stock; its counter is the number of positions to be bought.
	const canSeeStock = $derived(app.can('stock_view'));
	const restockCount = $derived(stockCount.restock);

	// «Отчёты» needs the right of the reports.
	const canSeeReports = $derived(app.can('reports_view'));

	const sections = $derived<NavSection[]>([
		{
			items: [
				{
					id: 'orders',
					label: ru.app.orders,
					icon: Wrench,
					href: ORDERS,
					count: inWorkCount(summary.current, app.statuses)
				},
				...(canSeeClients
					? [{ id: 'clients', label: ru.app.clients, icon: Users, href: CLIENTS }]
					: []),
				...(canSeeStock
					? [
							{
								id: 'stock',
								label: ru.app.stock,
								icon: Warehouse,
								href: STOCK,
								count: restockCount !== null && restockCount > 0 ? restockCount : undefined
							}
						]
					: []),
				...(app.cashSupported && app.can('cash_view')
					? [{ id: 'cash', label: ru.app.cash, icon: Wallet, href: CASH }]
					: []),
				...(canSeeReports
					? [{ id: 'reports', label: ru.app.reports, icon: ChartColumn, href: REPORTS }]
					: []),
				...(app.can('assignments_use')
					? [
							{
								id: 'assignments',
								label: ru.app.assignments,
								icon: ClipboardList,
								href: ASSIGNMENTS
							}
						]
					: [])
			]
		},
		...(counts === null
			? []
			: [
					{
						title: ru.app.attention,
						help: ru.help.attention(diagnosticsDays),
						items: attentionItems.length > 0 ? attentionItems : [allClear]
					}
				]),
		...(views.length > 0
			? [{ title: ru.app.views, help: ru.help.list.savedViews, items: views }]
			: []),
		{
			bottom: true,
			items: [
				{
					id: 'settings',
					label: ru.app.settings,
					icon: Settings,
					href: SETTINGS,
					count: updates.release ? 1 : undefined
				}
			]
		}
	]);

	const active = $derived.by(() => {
		if (page.url.pathname === CLIENTS) return 'clients';
		if (page.url.pathname === STOCK) return 'stock';
		if (page.url.pathname === REPORTS) return 'reports';
		if (page.url.pathname === CASH) return 'cash';
		if (page.url.pathname === ASSIGNMENTS) return 'assignments';
		// The template editor is opened from «Документы и реквизиты»: it belongs to «Настройки» too.
		if (page.url.pathname.startsWith(SETTINGS) || page.route.id?.startsWith('/(app)/templates/'))
			return 'settings';
		// The full card of an order belongs to «Заказы».
		if (page.url.pathname.startsWith(`${ORDERS}/`)) return 'orders';
		if (page.url.pathname !== ORDERS) return '';
		// The address in its own form: a saved view is current however its address was written.
		const search = viewToSearch(viewFromSearch(page.url.searchParams));
		const saved = savedViews.list.findIndex((v) => v.search === search);
		if (saved >= 0) return `view:${saved}`;
		const key = ATTENTION_KEYS.find((k) => k === page.url.searchParams.get('attention'));
		return key ? `attention:${key}` : 'orders';
	});
</script>

<SidebarNav {sections} {active} />
