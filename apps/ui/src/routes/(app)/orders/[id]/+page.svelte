<script lang="ts">
	import { display } from '#lib/design/prefs.svelte.js';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import { untrack } from 'svelte';
	import { afterNavigate, goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { app } from '#lib/app/context.svelte.js';
	import { pushRecent } from '#lib/app/recent.js';
	import { ru } from '#lib/i18n/ru.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { OrderActions, unsavedText } from '#lib/orders/actions.svelte.js';
	import type { OrderEditor } from '#lib/orders/editor.svelte.js';
	import { createOpenOrder } from '#lib/orders/open-order.svelte.js';
	import { dispute } from '#lib/orders/dispute.svelte.js';
	import DeleteOrderButton from '#lib/orders/DeleteOrderButton.svelte';
	import OrderDialogs from '#lib/orders/OrderDialogs.svelte';
	import OrderDates from '#lib/orders/OrderDates.svelte';
	import WorkFolder from '#lib/orders/WorkFolder.svelte';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import SaveIndicator from '#lib/orders/SaveIndicator.svelte';
	import { deviceOf } from '#lib/orders/view.js';
	import PrintMenu from '#lib/print/PrintMenu.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import DropdownMenu from '#lib/ui/DropdownMenu.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import StatusPicker from '#lib/ui/StatusPicker.svelte';
	import Tabs from '#lib/ui/Tabs.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import OrderWorkspace from '#lib/orders/OrderWorkspace.svelte';
	import { createOrderDictionaries } from '#lib/orders/order-dictionaries.svelte.js';
	const t = ru.order;
	const c = ru.card;

	const param = $derived(page.params.id ?? '');
	const id = $derived(/^\d+$/.test(param) ? Number(param) : null);

	const opened = createOpenOrder({
		busy: () => orderActions.issueOpen || orderActions.returnOpen || orderActions.warrantyOpen,
		onswap() {
			tab = 'order';
			editingDatesInHeader = null;
			orderActions.finishReview();
			orderActions.warrantyOpen = false;
			orderActions.deleteOpen = false;
		},
		onopen: (current) => pushRecent(current.id)
	});
	const editor = $derived(opened.editor);
	const shownClient = $derived(opened.client);
	const media = $derived(opened.media);
	const parts = $derived(opened.parts);
	const payments = $derived(opened.payments);
	const catalogs = createOrderDictionaries(() => true);
	const dictionaries = $derived(catalogs.value);
	const orderActions = new OrderActions(
		() => editor,
		() => payments,
		(created) => goto(resolve(`orders/${created}`))
	);
	const order = $derived(editor?.order ?? null);
	const issued = $derived(orderActions.issued);
	const canEdit = $derived(orderActions.canEdit);
	const canEditDates = $derived(canEdit && app.can('order_dates_edit'));
	const menu = $derived([
		...orderActions.menuItems,
		...(display.narrow ? orderActions.deleteMenuItems : [])
	]);

	const pointName = $derived(
		order?.service_point_id == null
			? ''
			: (app.points.find((p) => p.id === order.service_point_id)?.name ?? '')
	);

	$effect(() => {
		const n = id;
		untrack(() => void opened.open(n));
	});
	// The scanner or Ctrl K asking for this very order shows the card, not a panel over it.
	$effect(() => {
		const n = id;
		if (n !== null) return untrack(() => orderPanel.cardShows(n));
	});

	let workspace = $state<ReturnType<typeof OrderWorkspace> | null>(null);
	function hasChanges(ed: OrderEditor) {
		// «Назад» и закрытие вкладки могут не снять фокус с поля до проверки правок.
		workspace?.commitDeviceNotes();
		return ed.unsaved;
	}

	/**
	 * Before the card is left what is typed is saved. When it cannot be (no connection, a conflict to
	 * decide) the user stays here, the toast says why; false: stay.
	 */
	async function saved(ed: OrderEditor): Promise<boolean> {
		if (!hasChanges(ed)) return true;
		const ok = await ed.leave(() => dispute.ask(ed.order.id));
		// A dispute left undecided was asked about in its own dialog.
		if (!ok && editor === ed && ed.conflicts.size === 0)
			toast.show({ message: unsavedText(ed), tone: 'danger' });
		return ok;
	}

	// «←»: back where the card was opened from; opened by its address — to the list.
	let cameFromApp = false;
	afterNavigate(({ from, to }) => {
		cameFromApp = from !== null;
		warrantyTarget = to?.url.hash === '#warranty-cases' ? id : null;
	});
	let goingBack = false;
	async function back() {
		if (goingBack) return;
		goingBack = true;
		try {
			const ed = editor;
			if (ed && !(await saved(ed))) return;
			if (cameFromApp) history.back();
			else await goto(resolve('orders'));
		} finally {
			goingBack = false;
		}
	}

	// Any other way out (a link, Ctrl K, the browser's «Назад») waits for the save too and then goes on.
	// Closing or reloading the tab with unsaved changes gets the browser's own question. The sign-in page
	// is not held (`leaveGuard`): without a session nothing can be saved, and leaving the card tells what
	// was lost.
	leaveGuard<OrderEditor>({ editor: () => editor, unsaved: hasChanges, saved });

	// «Выдать» on Ctrl/⌘+Enter and the act on Ctrl/⌘P; the order panel over the card has its own.
	$effect(() => orderActions.issueShortcut(() => orderPanel.id === null));
	$effect(() => orderActions.printShortcut(() => orderPanel.id === null));

	let tab = $state('order');
	let scrollArea = $state<HTMLElement | null>(null);
	// Перенос строки дат между шапкой и вкладкой пересоздаёт OrderDates.
	// Пока открыт диалог, сохраняем его положение и введённые значения.
	let editingDatesInHeader = $state<boolean | null>(null);
	const datesInHeader = $derived(editingDatesInHeader ?? display.cardColumns);
	const saveFailed = $derived(
		editor?.lost || editor?.saveState === 'error' || editor?.saveState === 'conflict'
	);

	function selectTab(value: string) {
		if (value === tab) return;
		// После явного перехода на другую вкладку поздний ответ не должен вернуть фокус.
		if (value !== 'history') warrantyTarget = null;
		tab = value;
		if (scrollArea) scrollArea.scrollTop = 0;
	}

	// В низком окне WebKit при фокусе показывает только первую строку поля.
	// После штатной прокрутки доводим поле до ближайшего края видимой области.
	function revealTextArea(event: FocusEvent) {
		const field = event.target;
		if (!(field instanceof HTMLTextAreaElement)) return;
		requestAnimationFrame(() => {
			if (document.activeElement !== field) return;
			field.scrollIntoView({ block: 'nearest', inline: 'nearest' });
		});
	}

	let warrantyTarget = $state<number | null>(null);
	const TABS = [
		{ value: 'order', label: c.order },
		{ value: 'history', label: c.history },
		{ value: 'files', label: c.files }
	];
	const docTitle = $derived(order ? `${t.title(order.id)} · ${deviceOf(order)}` : t.title(id ?? 0));
</script>

<svelte:head><title>{docTitle}</title></svelte:head>

{#snippet dates(ed: OrderEditor)}
	<div class="meta num">
		{#if orderActions.canAcceptWarranty}
			<Button size="sm" variant="primary" onclick={() => (orderActions.warrantyOpen = true)}>
				{t.warrantyCase}
			</Button>
		{/if}
		{#key ed}
			<OrderDates
				editor={ed}
				{issued}
				editable={canEditDates}
				bind:open={
					() => editingDatesInHeader !== null,
					(open) => (editingDatesInHeader = open ? display.cardColumns : null)
				}
			/>
		{/key}
		{#if pointName}<span aria-hidden="true">·</span><span>{pointName}</span>{/if}
	</div>
{/snippet}

{#snippet picker()}
	<StatusPicker
		compact
		statuses={orderActions.pickable}
		value={orderActions.statusValue}
		disabled={issued || !canEdit}
		onchange={(next, previous) => void orderActions.pickStatus(next, previous)}
	/>
{/snippet}

<div class="order-page">
	<header class="head">
		<div class="frame toolbar">
			<div class="title">
				<div class="identity">
					<IconButton label={ru.common.back} icon={ArrowLeft} onclick={back} />
					<h1 class="num">{t.title(order?.id ?? id ?? 0)}</h1>
					{#if order}<span class="device" title={deviceOf(order)}>{deviceOf(order)}</span>{/if}
					{#if editor && !saveFailed}
						<div class="save-state"><SaveIndicator {editor} /></div>
					{/if}
				</div>
				{#if order}
					{#if media}
						{#key order.id}
							<WorkFolder kind="order" id={order.id} {order} client={shownClient} {media} full />
						{/key}
					{/if}
					<div class="actions">
						{#if display.phone}<div class="mobile-status">{@render picker()}</div>{/if}
						{#if !issued}
							<Button
								variant={orderActions.status?.kind === 'ready' ? 'primary' : 'secondary'}
								shortcut={display.phone ? undefined : 'Mod+Enter'}
								disabled={!canEdit || orderActions.pendingWarranty}
								onclick={() => orderActions.openIssue()}>{t.issue}</Button
							>
						{/if}
						<PrintMenu
							intakeCheck={!!order.checklist}
							outgoingCheck={!!order.outgoing_checklist}
							oncheck={(stage) => void orderActions.preview('intake_act', ['intake_act'], stage)}
							{issued}
							boughtOut={orderActions.boughtOut}
							wasIssued={order.issued_at !== null || !!order.device?.warranty_state}
							compact={display.phone}
							onprint={(kind, copies) => void orderActions.print(kind, copies)}
							onpreview={(kind, kinds) => void orderActions.preview(kind, kinds)}
						/>
						{#if !display.narrow && orderActions.canDelete}
							<DeleteOrderButton onclick={() => (orderActions.deleteOpen = true)} />
						{/if}
						{#if menu.length > 0}
							<DropdownMenu items={menu} label={t.moreActions}>
								{#snippet trigger(props)}
									<IconButton
										{...props}
										label={t.moreActions}
										icon={Ellipsis}
										variant="secondary"
									/>
								{/snippet}
							</DropdownMenu>
						{/if}
					</div>
				{/if}
			</div>
			{#if order && editor}
				{#if saveFailed}<div class="meta"><SaveIndicator {editor} /></div>{/if}
				{#if datesInHeader}{@render dates(editor)}{/if}
				{#if !display.phone}{@render picker()}{/if}
			{/if}
		</div>
	</header>

	{#if editor}
		<!-- One markup for any width: the card is not rebuilt (nor the focus lost) when the window
		     crosses 1024px; only the tab list and the tab semantics of the panes change. -->
		<Tabs
			bind:value={() => tab, selectTab}
			items={TABS}
			hideList={display.cardColumns}
			class="order-tabs"
		>
			<div class="scroll" bind:this={scrollArea} onfocusin={revealTextArea}>
				<div class="frame body">
					{#if editor.order.deleted_at}
						<div class="deleted-notice"><Callout tone="warning">{t.deletedReadOnly}</Callout></div>
					{/if}
					<OrderWorkspace
						bind:this={workspace}
						{editor}
						{opened}
						{id}
						{dictionaries}
						{orderActions}
						bind:tab
						bind:warrantyTarget
					>
						{#snippet beforeFields()}{#if editor && !datesInHeader}{@render dates(
									editor
								)}{/if}{/snippet}
					</OrderWorkspace>
				</div>
			</div>
		</Tabs>
	{:else}
		<div class="frame body scroll">
			{#if id === null || opened.notFound}
				<EmptyState title={c.notFound(param)} description={c.notFoundHint}>
					{#snippet actions()}
						<Button size="sm" href={resolve('orders')}>{ru.app.toOrders}</Button>
					{/snippet}
				</EmptyState>
			{:else if opened.loadError}
				<Callout tone="danger" title={t.loadFailed}>
					{opened.loadError}
					{#snippet actions()}
						<Button size="sm" onclick={() => void opened.open(id)}>{ru.common.retry}</Button>
					{/snippet}
				</Callout>
			{:else}
				<div class="loading" aria-busy="true">
					<Skeleton height="1.25rem" width="40%" />
					<Skeleton height="4rem" />
					<Skeleton height="4rem" />
					<Skeleton height="2.5rem" width="70%" />
				</div>
			{/if}
		</div>
	{/if}
</div>

<OrderDialogs
	actions={orderActions}
	{dictionaries}
	{parts}
	client={shownClient}
	ondeleted={() => void back()}
/>

<style>
	/* Шапка и вкладки занимают свою высоту. Поля прокручиваются ниже них,
	   в том числе при фокусе с клавиатуры и переходе к гарантийному случаю. */
	.order-page,
	.order-page :global(.order-tabs) {
		display: flex;
		flex-direction: column;
		min-height: 0;
	}
	.order-page {
		container: order-page / size;
		height: 100%;
		--gutter: var(--space-4);
		--edge: var(--space-6);
	}
	.order-page :global(.order-tabs),
	.scroll {
		flex: 1;
		min-height: 0;
	}
	.scroll {
		overflow: auto;
		scroll-padding-block: var(--gutter);
	}
	.frame {
		box-sizing: border-box;
		width: 100%;
		max-width: 80rem;
		margin: 0 auto;
		padding-inline: var(--edge);
	}
	.body {
		padding-block: var(--gutter) var(--space-8);
	}
	.deleted-notice {
		margin-block-end: var(--gutter);
	}
	.head {
		flex: none;
		max-height: 50%;
		overflow: auto;
		background: var(--surface);
		border-bottom: 1px solid var(--border);
	}
	.toolbar {
		display: flex;
		flex-direction: column;
		gap: var(--space-1-5);
		padding-block: var(--space-3);
	}
	.order-page :global(.mw-tabs-list) {
		flex: none;
		background: var(--surface);
		padding-inline: var(--edge);
	}
	.title,
	.identity,
	.actions {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
	}
	.identity {
		flex: 1;
	}
	.actions {
		flex: none;
	}
	h1 {
		flex: none;
		margin: 0;
		font-size: var(--text-2xl);
		font-weight: 600;
	}
	.device {
		min-width: 0;
		overflow: hidden;
		color: var(--text-2);
		font-size: var(--text-lg);
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.meta,
	.save-state {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		overflow-wrap: anywhere;
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.save-state {
		min-width: 0;
		white-space: nowrap;
	}
	.save-state :global(.save > span) {
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.save-state:not(:has(:global(.save > *))),
	.save-state :global(.save > [aria-hidden]) {
		display: none;
	}
	.loading {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	:global([data-width='xs']) .order-page {
		--edge: var(--space-2);
		--gutter: var(--space-3);
	}
	:global([data-width='xs']) .toolbar {
		padding-block: var(--space-2);
	}
	:global([data-width='xs']) h1 {
		font-size: var(--text-xl);
	}
	:global([data-width='xs']) .order-page :global(.mw-tab) {
		flex: 1;
		justify-content: center;
		padding-inline: var(--space-1);
	}
	:global([data-width='xs']) .title {
		flex-wrap: wrap;
	}
	:global([data-width='xs']) .actions {
		flex-basis: 100%;
		flex-wrap: wrap;
		gap: var(--space-1-5);
	}
	.mobile-status {
		flex: 1 1 9rem;
		min-width: 0;
	}
	:global([data-width='xs']) .identity:has(:global(.save > *)) .device {
		display: none;
	}
	:global([data-width='xs']) .meta {
		padding-inline: var(--space-2);
	}

	/* В низком окне вкладки прокручиваются вместе с полями. Действия остаются на месте. */
	@container order-page (max-height: 20rem) {
		.order-page :global(.order-tabs) {
			overflow: auto;
			scroll-padding-block: var(--gutter);
		}
		:global(.order-tabs) .scroll {
			overflow: visible;
			flex: none;
		}
		:global([data-width='xs']) .toolbar {
			padding-block: var(--space-0-5);
		}
		:global([data-width='xs']) .title,
		:global([data-width='xs']) .actions {
			gap: var(--space-1);
		}
		:global([data-width='xs']) .identity {
			flex: 0 0 auto;
		}
		:global([data-width='xs']) .save-state {
			max-width: var(--space-5);
		}
		.save-state :global(.saved) {
			text-overflow: clip;
		}
		:global([data-width='xs']) .device {
			display: none;
		}
		:global([data-width='xs']) .actions {
			flex: 1 1 13rem;
			flex-wrap: nowrap;
		}
		.mobile-status :global(.trigger) {
			gap: var(--space-1);
			padding-inline: 0 var(--space-1);
			border-radius: var(--radius-md);
		}
		.mobile-status :global(.badge) {
			padding-inline: var(--space-1);
			border-radius: var(--radius-md);
		}
		.mobile-status :global(.dot) {
			display: none;
		}
		.mobile-status :global(.badge span:last-child) {
			display: -webkit-box;
			-webkit-box-orient: vertical;
			-webkit-line-clamp: 2;
			line-clamp: 2;
			overflow: hidden;
		}
	}
</style>
