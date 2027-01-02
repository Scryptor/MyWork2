<!-- The frame of every screen of the program (spec 5.1): shell, global search, the scanner, and the
     layers that open from anywhere: the order panel, the intake sheet and the preview of a document. -->
<script lang="ts">
	import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
	import Bookmark from '@lucide/svelte/icons/bookmark';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import FileText from '@lucide/svelte/icons/file-text';
	import Keyboard from '@lucide/svelte/icons/keyboard';
	import KeyRound from '@lucide/svelte/icons/key-round';
	import LogOut from '@lucide/svelte/icons/log-out';
	import Monitor from '@lucide/svelte/icons/monitor';
	import Moon from '@lucide/svelte/icons/moon';
	import Palette from '@lucide/svelte/icons/palette';
	import Plus from '@lucide/svelte/icons/plus';
	import ScanBarcode from '@lucide/svelte/icons/scan-barcode';
	import Settings from '@lucide/svelte/icons/settings';
	import Sun from '@lucide/svelte/icons/sun';
	import Type from '@lucide/svelte/icons/type';
	import ZoomIn from '@lucide/svelte/icons/zoom-in';
	import ZoomOut from '@lucide/svelte/icons/zoom-out';
	import { onDestroy, untrack } from 'svelte';
	import { afterNavigate, goto } from '$app/navigation';
	import { menuPreferences, watchLocalStatusLinks } from '#lib/context-menu/preferences.svelte.js';
	import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';
	import ContextMenu from '#lib/ui/ContextMenu.svelte';
	import { resolve } from '$app/paths';
	import type { ResolvedPathname } from '$app/types';
	import { page } from '$app/state';
	import type { OrderListItem } from '$api/OrderListItem';
	import { logout, revokeToken } from '#lib/api/auth.js';
	import { ApiError, errorMessage, setUnauthenticatedHandler } from '#lib/api/client.js';
	import { getClient, listClients } from '#lib/api/clients.js';
	import { listStock } from '#lib/api/stock.js';
	import { listDevices } from '#lib/api/devices.js';
	import { deviceWindow } from '#lib/devices/history.svelte.js';
	import DeviceHistoryDialog from '#lib/devices/DeviceHistoryDialog.svelte';
	import { getOrder, listOrders, ordersByBarcode } from '#lib/api/orders.js';
	import {
		clearToken,
		expireToken,
		setSessionLostHandler,
		type LostReason
	} from '#lib/api/session.js';
	import AppSidebar, { ATTENTION_ICONS } from '#lib/app/AppSidebar.svelte';
	import AppTopBar from '#lib/app/AppTopBar.svelte';
	import ChangePasswordDialog from '#lib/app/ChangePasswordDialog.svelte';
	import { app } from '#lib/app/context.svelte.js';
	import {
		cashNoticeRecipient,
		createCashNoticeCheck,
		showLegacyCashNotice
	} from '#lib/app/cash-review-notice.js';
	import { programSections, savedViewHref } from '#lib/app/sections.js';
	import Tags from '@lucide/svelte/icons/tags';
	import { savedViews } from '#lib/orders/saved-views.svelte.js';
	import { loginPath } from '#lib/app/login.js';
	import { clearLoginNotices, queueLoginNotice, queueExpiryNotice } from '#lib/app/login-notice.js';
	import {
		confirmSessionEnd,
		discardQueues,
		resetSession,
		sessionEpoch,
		settleQueues
	} from '#lib/app/session-reset.js';
	import UnsavedLogoutDialog from '#lib/app/UnsavedLogoutDialog.svelte';
	import {
		createPaletteSearch,
		loadRecent,
		paletteGroups,
		type PaletteOrder,
		type PaletteResults
	} from '#lib/app/palette.js';
	import { recentIds } from '#lib/app/recent.js';
	import { resolveScan } from '#lib/app/scan.js';
	import ScanChoiceDialog from '#lib/app/ScanChoiceDialog.svelte';
	import ScanDialog from '#lib/scan/ScanDialog.svelte';
	import { ATTENTION_KEYS, summary } from '#lib/app/summary.svelte.js';
	import { forgetDraft } from '#lib/intake/draft.js';
	import { sendCommentDrafts } from '#lib/orders/comment-drafts.svelte.js';
	import { clientHref } from '#lib/clients/view.js';
	import { registerHotkey } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { prefs, type ThemePref } from '#lib/design/prefs.svelte.js';
	import { readStorage, writeStorage } from '#lib/design/storage.js';
	import { installScanner, type ScanResult } from '#lib/design/scanner.js';
	import { maintainVps } from '#lib/platform/vps-maintenance.js';
	import { ru } from '#lib/i18n/ru.js';
	import { interruptedImportNotice, reportRoute } from '#lib/import/report.js';
	import { autoSize, stepSize } from '#lib/settings/size.js';
	import UpdateNotices from '#lib/settings/UpdateNotices.svelte';
	import { intake } from '#lib/intake/intake.svelte.js';
	import IntakeSheet from '#lib/intake/IntakeSheet.svelte';
	import { onOrderChanged } from '#lib/orders/events.js';
	import { stockItemHref } from '#lib/stock/view.js';
	import { watchListChanges } from '#lib/api/order-events.js';
	import { stockCount } from '#lib/stock/summary.svelte.js';
	import DisputeDialog from '#lib/orders/DisputeDialog.svelte';
	import OrderPanel from '#lib/orders/OrderPanel.svelte';
	import DiagnosticInbox from '#lib/diagnostics/Inbox.svelte';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import DocumentPreview from '#lib/print/DocumentPreview.svelte';
	import { preview, printDocument } from '#lib/print/print.svelte.js';
	import AppShell from '#lib/ui/shell/AppShell.svelte';
	import BottomNav from '#lib/ui/shell/BottomNav.svelte';
	import type { NavItem } from '#lib/ui/shell/nav.js';
	import Button from '#lib/ui/Button.svelte';
	import CommandPalette from '#lib/ui/CommandPalette.svelte';
	import type { CommandItem } from '#lib/ui/commands.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Select from '#lib/ui/Select.svelte';
	import ShortcutsHelp from '#lib/ui/ShortcutsHelp.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();

	const sidebarKey = 'mw.sidebarPinned';
	let sidebarPinned = $state(readStorage(sidebarKey) !== 'false');
	function setSidebarPinned(pinned: boolean) {
		sidebarPinned = pinned;
		writeStorage(sidebarKey, String(pinned));
	}

	const canIntake = $derived(app.can('orders_create'));
	const vpsOwner = $derived(
		!!app.server.vps_id && app.can('settings_manage') && app.can('users_manage')
	);
	$effect(() => {
		if (vpsOwner) {
			return maintainVps(() => toast.show({ message: ru.vps.expiring, tone: 'danger' }));
		}
	});
	const here = () => page.url.pathname + page.url.search;
	let signedOut = $state(false);
	const menuOwner = $derived(signedOut ? undefined : app.me.user_id);
	const localPublication = $derived(menuOwner === null && !!app.settings.status_url?.trim());
	$effect(() => {
		if (localPublication) return untrack(watchLocalStatusLinks);
	});
	$effect(() => {
		const user = menuOwner;
		if (user === undefined) return;
		untrack(() => void menuPreferences.load(user));
		return menuRuntime.onSetup(
			(section) => void openScreen(resolve(`settings/context-menus?section=${section}`))
		);
	});
	afterNavigate(menuRuntime.reset);
	onDestroy(() => {
		menuRuntime.reset();
		orderPanel.cancelAction();
	});

	// A session that ends while the program is open (expired, closed elsewhere): sign in again here.
	$effect(() => {
		setUnauthenticatedHandler(() => {
			queueExpiryNotice(ru.auth.sessionExpired);
			expireToken();
			if (page.url.pathname !== '/login') void goto(resolve(loginPath(here())));
		});
		return () => setUnauthenticatedHandler(() => {});
	});

	// Another tab signed out, or in as someone else: this tab's session is over. Its edits are given up
	// (the token they belong to is closed, and the next one is not this user's), its screens go.
	$effect(() => {
		setSessionLostHandler((reason, token) => void sessionEnded(reason, token));
		return () => setSessionLostHandler(() => {});
	});
	async function sessionEnded(reason: LostReason, token: string) {
		// The token this tab had is closed on the server (nobody else uses it); an expired one is dead.
		if (reason === 'changed') void revokeToken(token);
		discardQueues();
		// The login page shows the notice after its own reset (which clears toasts). `loginPath` always
		// leads to `/login`, and this layout is not mounted there, so the page does mount and takes it;
		// a notice left from an earlier end that never reached the page is dropped first.
		clearLoginNotices();
		queueLoginNotice({
			message: reason === 'expired' ? ru.auth.sessionExpired : ru.auth.sessionChanged
		});
		// The login page resets everything the user left in memory when it opens.
		signedOut = true;
		await goto(resolve(loginPath(here())));
	}

	// Signing out (spec 6.11): the edits still on their way go first, under this user's token; what cannot
	// be sent in 5 s is asked about. Then the token goes, the login page opens, and everything the user
	// left in memory is reset (the screens are gone by then, so none reads a reset singleton).
	type Decision = 'settled' | 'discard' | 'stay';
	type Reason = 'logout' | 'password';
	let question = $state.raw<{ reason: Reason; resolve: (choice: Decision) => void } | null>(null);
	let unsavedBusy = $state(false);
	let unsavedFailed = $state(false);
	let leaving = false;
	async function settleOrAsk(reason: Reason): Promise<Decision> {
		const epoch = sessionEpoch();
		if (question || !(await confirmSessionEnd()) || epoch !== sessionEpoch()) return 'stay';
		const saved = await settleQueues();
		if (epoch !== sessionEpoch() || question) return 'stay';
		if (saved) return 'settled';
		unsavedFailed = false;
		return new Promise((resolve) => (question = { reason, resolve }));
	}
	function decide(choice: Decision) {
		question?.resolve(choice);
		question = null;
	}
	onDestroy(() => decide('stay'));
	async function retrySave() {
		if (!question || unsavedBusy) return;
		const pending = question;
		unsavedBusy = true;
		unsavedFailed = false;
		try {
			sendCommentDrafts();
			const saved = await settleQueues();
			if (pending !== question) return;
			if (saved) decide('settled');
			else unsavedFailed = true;
		} finally {
			unsavedBusy = false;
		}
	}
	async function signOut() {
		if (leaving) return;
		leaving = true;
		try {
			const choice = await settleOrAsk('logout');
			if (choice === 'stay') return;
			if (choice === 'discard') discardQueues();
			await finishSignOut();
		} finally {
			leaving = false;
		}
	}
	async function finishSignOut() {
		// Решение выйти уже принято. Ответы фоновых запросов с закрытым сеансом
		// не должны открывать прежний заказ при входе следующего сотрудника.
		setUnauthenticatedHandler(() => {});
		try {
			await logout();
		} catch {
			// Сеанс уже сменился в соседней вкладке. Там мог войти другой сотрудник.
			return;
		}
		signedOut = true;
		await goto(resolve('/login'));
		resetSession();
		// Only signing out takes the draft of the intake away; an expired session keeps it.
		forgetDraft();
	}

	let passwordOpen = $state(false);
	/** The server closed every session of the user: sign in with the new password. */
	async function passwordChanged() {
		// Только успешная смена пароля завершает сеанс и разрешает отбросить остаток.
		discardQueues();
		clearToken();
		signedOut = true;
		const to = resolve(loginPath(here()));
		// The login page resets the session (and its toasts): it shows the notice after that.
		clearLoginNotices();
		queueLoginNotice({ message: ru.password.changed, tone: 'success' });
		await goto(to);
	}

	// После изменения срока обновляем число заказов рядом с новой подписью.
	const diagnosticsDays = $derived(app.settings.diagnostics_overdue_days);
	$effect(() => {
		void diagnosticsDays;
		summary.refresh(app.point);
	});
	$effect(() => onOrderChanged(() => summary.refresh(app.point)));
	// При замене базы все сеансы закрываются. Итог и повторный вход показывает мастер импорта,
	// фоновая подписка не должна раньше него получить 401 и увести пользователя со страницы.
	const importing = $derived(page.url.pathname.startsWith(resolve('settings/import')));
	const cashRecipient = $derived(cashNoticeRecipient());
	const cashNoticeSection = $derived(
		importing ? 'import' : page.url.pathname === resolve('cash') ? 'cash' : 'other'
	);
	const shouldCheckCash = createCashNoticeCheck();
	$effect(() => {
		if (signedOut || !shouldCheckCash(cashRecipient, cashNoticeSection)) return;
		const controller = new AbortController();
		void showLegacyCashNotice(cashRecipient, controller.signal, (path) =>
			openScreen(resolve(path))
		);
		return () => controller.abort();
	});
	const interrupted = $derived.by(() => {
		const job = app.me.interrupted_import;
		return job?.import_id == null ? '' : JSON.stringify([job.import_id, job.error]);
	});
	$effect(() => {
		if (!interrupted) return;
		const notice = interruptedImportNotice(
			untrack(() => app.me.interrupted_import),
			(id) => {
				void goto(resolve(reportRoute(id)));
			}
		);
		if (!notice) return;
		// В самом отчёте повторять уведомление не нужно.
		if (untrack(() => importing)) return;
		const key = toast.show(notice);
		return () => toast.dismiss(key);
	});
	$effect(() => {
		if (!importing) return watchListChanges('orders', () => summary.refresh(app.point));
	});
	$effect(() => {
		if (!importing && app.can('stock_view'))
			return watchListChanges('stock', () => stockCount.refresh());
	});
	// «Склад» of the sidebar counts what is to be bought; it is the same for every point.
	$effect(() => {
		if (app.can('stock_view')) stockCount.refresh();
	});

	// Global search (spec 6.10).
	let paletteOpen = $state(false);
	let paletteQuery = $state('');
	let results = $state.raw<PaletteResults | null>(null);
	let recent = $state.raw<PaletteOrder[]>([]);
	const search = createPaletteSearch(
		{ listOrders, getOrder, listClients, listStock, listDevices },
		{
			result: (r) => (results = r),
			// Results from the other sections stay available when one request fails.
			error: (e) => {
				toast.show({ message: errorMessage(e), tone: 'danger' });
			}
		}
	);
	$effect(() => () => search.cancel());
	$effect(() => {
		if (!paletteOpen) return untrack(() => search.cancel());
		const query = paletteQuery;
		const access = { clients: app.can('clients_view') || canIntake, stock: app.can('stock_view') };
		untrack(() => search.search(query, access));
	});
	$effect(() => {
		if (!paletteOpen) return;
		untrack(() => {
			void loadRecent(recentIds(), { getOrder, getClient }).then((r) => (recent = r));
		});
	});
	// Only answers to the query in the field: Enter never opens what an older query found.
	const current = $derived(
		results !== null && results.query === paletteQuery.trim() ? results : null
	);
	const searching = $derived(paletteQuery.trim() !== '' && current === null);

	const THEME_ICONS = { light: Sun, dark: Moon, system: Monitor } as const;
	$effect(() => {
		if (!app.usesLabels) return;
		const refresh = () => {
			if (document.visibilityState === 'visible') void app.refreshLabels();
		};
		untrack(() => void app.refreshLabels());
		document.addEventListener('visibilitychange', refresh);
		return () => document.removeEventListener('visibilitychange', refresh);
	});
	const commands = $derived<CommandItem[]>([
		...(app.labelsEnabled && (app.can('labels_print') || app.can('labels_manage'))
			? [
					{
						id: 'cmd:labels',
						label: ru.app.labels,
						icon: Tags,
						keywords: ['термопечать', 'термопринтер', 'наклейки', 'GoDEX']
					}
				]
			: []),
		...(canIntake
			? [
					{
						id: 'cmd:intake',
						label: ru.app.intakeDevice,
						icon: Plus,
						shortcut: workspaceKeys.value.intake
					}
				]
			: []),
		{ id: 'cmd:scan', label: ru.scan.open, icon: ScanBarcode },
		...(['light', 'dark', 'system'] as const).map((t) => ({
			id: `cmd:theme:${t}`,
			label: ru.app.themeCommand[t],
			icon: THEME_ICONS[t]
		})),
		{
			id: 'cmd:blankAct',
			label: ru.print.documents.blank_intake_act,
			icon: FileText,
			keywords: [ru.print.print, ru.print.blankKeyword]
		},
		{ id: 'cmd:settings', label: ru.app.settings, icon: Settings },
		{ id: 'cmd:appearance', label: ru.settings.appearance, icon: Palette },
		{ id: 'cmd:shortcuts', label: ru.shortcuts.settings, icon: Keyboard },
		{ id: 'cmd:sizeUp', label: ru.shortcuts.sizeUp, icon: ZoomIn, shortcut: 'Mod+Plus' },
		{ id: 'cmd:sizeDown', label: ru.shortcuts.sizeDown, icon: ZoomOut, shortcut: 'Mod+Minus' },
		{ id: 'cmd:sizeAuto', label: ru.shortcuts.sizeAuto, icon: Type, shortcut: 'Mod+0' },
		...ATTENTION_KEYS.map((k) => ({
			id: `cmd:attention:${k}`,
			label: `${ru.app.attention}: ${ru.app.attentionItems[k].toLowerCase()}`,
			icon: ATTENTION_ICONS[k]
		}))
	]);
	const groups = $derived(
		paletteGroups({
			query: paletteQuery,
			orders: current?.orders ?? [],
			devices: current?.devices ?? [],
			exact: current?.exact ?? null,
			clients: current?.clients ?? [],
			stock: current?.stock ?? [],
			recent,
			commands,
			statusOf: (id) => app.statusById(id)
		})
	);

	// В развороте новый экран был бы закрыт заказом. Сначала дожидаемся его сохранения.
	async function openScreen(path: ResolvedPathname) {
		if (orderPanel.expanded && !(await orderPanel.close())) return;
		await goto(path);
	}

	function onselect(item: CommandItem, opts: { alt: boolean }) {
		const [kind, ...rest] = item.id.split(':');
		const value = rest.join(':');
		if (kind === 'device') return deviceWindow.open({ id: Number(value) });
		if (kind === 'order') {
			const id = Number(value);
			if (!opts.alt) return void orderPanel.open(id);
			return void openScreen(resolve(`orders/${id}`));
		}
		// A client: their panel on «Клиенты», with their orders.
		if (kind === 'client') return void openScreen(resolve(clientHref(Number(value))));
		if (kind === 'stock') return void openScreen(resolve(stockItemHref(Number(value))));
		const [command, arg] = value.split(':');
		if (command === 'intake') intake.open();
		else if (command === 'labels') void openScreen(resolve('labels'));
		else if (command === 'scan') scannerOpen = true;
		else if (command === 'blankAct') void printDocument('blank_intake_act', {});
		else if (command === 'theme') prefs.set({ theme: arg as ThemePref });
		else if (command === 'settings') void openScreen(resolve('settings'));
		else if (command === 'appearance') void openScreen(resolve('settings/appearance'));
		else if (command === 'shortcuts') void openScreen(resolve('settings/shortcuts'));
		else if (command === 'sizeUp') stepSize(1);
		else if (command === 'sizeDown') stepSize(-1);
		else if (command === 'sizeAuto') autoSize();
		else if (command === 'attention') void openScreen(resolve(`orders?attention=${arg}`));
	}

	// The scanner works from anywhere outside fields and modals; a scan into a field stays there.
	let choice = $state.raw<{ code: string; orders: OrderListItem[] }>({ code: '', orders: [] });
	let choiceOpen = $state(false);
	let scannerOpen = $state(false);
	const byNumber = (n: number) =>
		getOrder(n).catch((e: unknown) => {
			if (e instanceof ApiError && e.status === 404) return null;
			throw e;
		});
	async function onscan(scan: ScanResult) {
		try {
			const action = await resolveScan(scan, { byBarcode: ordersByBarcode, byNumber });
			if (action.kind === 'open') void orderPanel.open(action.id);
			else if (action.kind === 'choose') {
				choice = { code: scan.kind === 'barcode' ? scan.value : '', orders: action.orders };
				choiceOpen = true;
			} else if (action.kind === 'notFound') toast.show({ message: action.text, tone: 'danger' });
			else {
				paletteQuery = action.text;
				paletteOpen = true;
			}
		} catch (e) {
			toast.show({ message: errorMessage(e), tone: 'danger' });
		}
	}
	$effect(() =>
		installScanner((scan) => {
			if (!layers.blocking) void onscan(scan);
		})
	);

	// Keys of the frame; Ctrl/⌘+F and ? come with the palette and the help.
	$effect(() => {
		if (canIntake) return registerHotkey(workspaceKeys.value.intake, () => intake.open());
	});
	// The size of the program replaces the browser zoom (spec decision 49): the keys work in fields and
	// over dialogs, like the zoom they replace.
	const SIZE_KEYS = { allowInFields: true, allowWithOverlay: true };
	$effect(() => registerHotkey('Mod+Plus', () => stepSize(1), SIZE_KEYS));
	$effect(() => registerHotkey('Mod+Minus', () => stepSize(-1), SIZE_KEYS));
	$effect(() => registerHotkey('Mod+0', () => autoSize(), SIZE_KEYS));
	const SHORTCUTS = $derived([
		{
			title: ru.shortcuts.general,
			items: [
				{ label: ru.shortcuts.find, shortcut: workspaceKeys.value.find },
				{ label: ru.shortcuts.intake, shortcut: workspaceKeys.value.intake },
				{ label: ru.shortcuts.undo, shortcut: workspaceKeys.value.undo },
				{ label: ru.shortcuts.help, shortcut: workspaceKeys.value.help },
				{ label: ru.shortcuts.close, shortcut: 'Escape' }
			]
		},
		{
			title: ru.shortcuts.display,
			items: [
				{ label: ru.shortcuts.sizeUp, shortcut: 'Mod+Plus' },
				{ label: ru.shortcuts.sizeDown, shortcut: 'Mod+Minus' },
				{ label: ru.shortcuts.sizeAuto, shortcut: 'Mod+0' }
			]
		},
		{
			title: ru.shortcuts.list,
			items: [
				{ label: ru.shortcuts.filter, shortcut: workspaceKeys.value.filter },
				{ label: ru.shortcuts.nextRow, shortcut: 'ArrowDown' },
				{ label: ru.shortcuts.openOrder, shortcut: 'Enter' }
			]
		},
		{
			title: ru.shortcuts.panel,
			items: [
				{ label: ru.shortcuts.neighbour, shortcut: 'Alt+ArrowDown' },
				{ label: ru.shortcuts.malfunction, shortcut: workspaceKeys.value.malfunction },
				{ label: ru.shortcuts.workDone, shortcut: workspaceKeys.value.workDone },
				{ label: ru.shortcuts.issue, shortcut: 'Mod+Enter' },
				{ label: ru.shortcuts.printAct, shortcut: workspaceKeys.value.printAct }
			]
		}
	]);
	let helpOpen = $state(false);

	let moreOpen = $state(false);
	const sections = $derived(
		programSections((p) => app.can(p), app.cashSupported, app.labelsEnabled)
	);
	const inBottom = (item: NavItem) => item.id === 'orders' || item.id === 'clients';
	const BOTTOM = $derived<NavItem[]>([
		...sections.filter(inBottom),
		{ id: 'more', label: ru.common.more, icon: Ellipsis }
	]);
	const moreSections = $derived(sections.filter((item) => !inBottom(item)));
	const canSeeStock = $derived(app.can('stock_view'));
	const bottomActive = $derived(
		page.url.pathname === resolve('orders') || page.url.pathname.startsWith(`${resolve('orders')}/`)
			? 'orders'
			: page.url.pathname === resolve('clients')
				? 'clients'
				: ''
	);
	/** The point of the top bar, on a phone in «Ещё»; 0 stands for «Все точки» (ids start at 1). */
	const ALL_POINTS = 0;
	const pointItems = $derived([
		{ value: ALL_POINTS, label: ru.app.allPoints },
		...app.activePoints.map((p) => ({ value: p.id, label: p.name }))
	]);
	function bottomNavigate(id: string) {
		if (id === 'more') moreOpen = true;
	}
</script>

{#if signedOut}
	<div class="app signing-out" role="status">{ru.app.signingOut}</div>
{:else}
	<div class="app" inert={orderPanel.expanded}>
		<AppShell bind:pinned={() => sidebarPinned, setSidebarPinned}>
			{#snippet topbar()}
				<AppTopBar
					onsearch={() => (paletteOpen = true)}
					onscan={() => (scannerOpen = true)}
					onintake={canIntake ? () => intake.open() : undefined}
					onchangepassword={() => (passwordOpen = true)}
					onlogout={() => void signOut()}
				/>
			{/snippet}
			{#snippet sidebar()}
				<AppSidebar />
			{/snippet}
			{#snippet bottomNav()}
				<BottomNav
					items={BOTTOM}
					active={bottomActive}
					primary={canIntake
						? { label: ru.app.intake, icon: Plus, onclick: () => intake.open() }
						: undefined}
					onnavigate={bottomNavigate}
				/>
			{/snippet}
			{@render children()}
		</AppShell>
	</div>

	<OrderPanel />
	<ContextMenu />
	{#if !importing && app.can('orders_edit')}
		{#key app.me.user_id}
			<DiagnosticInbox canMove={app.can('orders_delete')} />
		{/key}
	{/if}
	{#if deviceWindow.source}
		{#key deviceWindow.source}<DeviceHistoryDialog source={deviceWindow.source} />{/key}
	{/if}
	<DisputeDialog />
	<UpdateNotices />

	<IntakeSheet />
	{#if preview.current?.thermal}
		{#key preview.current}
			{@const current = preview.current}
			{#await import('#lib/labels/ThermalDialog.svelte') then view}
				<view.default
					job={current.thermal!}
					code={current.target.code}
					copies={current.copies}
					onclose={() => preview.close()}
					onstandard={() => preview.standard()}
				/>
			{:catch}
				<Dialog open title="Этикетка" onclose={() => preview.close()}
					>Не удалось открыть предпросмотр. Обновите страницу и попробуйте снова.</Dialog
				>
			{/await}
		{/key}
	{:else}
		<DocumentPreview request={preview.current} onclose={() => preview.close()} />
	{/if}

	<CommandPalette
		bind:open={paletteOpen}
		bind:query={paletteQuery}
		{groups}
		loading={searching}
		{onselect}
	/>
	{#if scannerOpen}
		<ScanDialog
			bind:open={scannerOpen}
			canViewStock={canSeeStock}
			canEditStock={app.can('stock_edit')}
			onorder={onscan}
			onitem={(id) => void openScreen(resolve(stockItemHref(id)))}
			onmoved={(message) => toast.show({ message, tone: 'success' })}
		/>
	{/if}
	<ScanChoiceDialog
		bind:open={choiceOpen}
		code={choice.code}
		orders={choice.orders}
		onchoose={(id) => void orderPanel.open(id)}
	/>
	<ShortcutsHelp bind:open={helpOpen} groups={SHORTCUTS} />
	{#if !app.me.open_mode}
		<ChangePasswordDialog
			bind:open={passwordOpen}
			onbeforechange={async () => (await settleOrAsk('password')) !== 'stay'}
			onchanged={() => void passwordChanged()}
		/>
	{/if}
	{#if question}
		<UnsavedLogoutDialog
			bind:open={() => true, (v) => !v && decide('stay')}
			reason={question.reason}
			busy={unsavedBusy}
			failed={unsavedFailed}
			onsave={() => void retrySave()}
			onleave={() => decide('discard')}
		/>
	{/if}
	<Dialog bind:open={moreOpen} title={ru.common.more} position="bottom">
		<div class="more">
			{#if app.activePoints.length > 0}
				<Select
					label={ru.app.point}
					items={pointItems}
					bind:value={
						() => app.point ?? ALL_POINTS,
						(v) => (app.point = v === null || v === ALL_POINTS ? null : v)
					}
				/>
			{/if}
			{#each moreSections as item (item.id)}
				<Button icon={item.icon} href={item.href} onclick={() => (moreOpen = false)}
					>{item.label}</Button
				>
			{/each}
			{#if savedViews.list.length}
				<h3>{ru.app.views}</h3>
				{#each savedViews.list as view, i (i)}
					<Button
						icon={Bookmark}
						href={savedViewHref(view.search)}
						onclick={() => (moreOpen = false)}>{view.name}</Button
					>
				{/each}
			{/if}
			<Button icon={Settings} href={resolve('settings')} onclick={() => (moreOpen = false)}
				>{ru.app.settings}</Button
			>
			{#if !app.me.open_mode}
				<Button
					icon={KeyRound}
					onclick={() => {
						moreOpen = false;
						passwordOpen = true;
					}}>{ru.app.changePassword}</Button
				>
				<Button
					icon={LogOut}
					onclick={() => {
						moreOpen = false;
						void signOut();
					}}>{ru.app.logout}</Button
				>
			{/if}
		</div>
	</Dialog>
{/if}

<style>
	.signing-out {
		display: grid;
		place-items: center;
	}
	/* The shell fills the window: tables need a definite height to draw only the visible rows. */
	.app {
		height: 100vh;
		height: 100dvh;
	}
	.more h3 {
		margin: var(--space-1) 0 0;
		font-size: var(--text-md);
	}
	.more :global(.btn) {
		max-width: 100%;
	}
	.more {
		display: flex;
		flex-direction: column;
		align-items: stretch;
		gap: var(--space-3);
	}
</style>
