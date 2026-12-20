<!-- The full order card (spec 6.3): the fields on the left, statuses, warranty cases and the whole
     history on the right; narrower than 1024px the two are tabs. Edits save by themselves as in the
     panel; the status, «Выдать» and ⋯ are the panel's too. -->
<script lang="ts">
	import { latestCommentId } from '#lib/orders/comment-drafts.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import CalendarClock from '@lucide/svelte/icons/calendar-clock';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import FolderOpen from '@lucide/svelte/icons/folder-open';
	import History from '@lucide/svelte/icons/history';
	import Images from '@lucide/svelte/icons/images';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { tick, untrack } from 'svelte';
	import { afterNavigate, goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Client } from '$api/Client';
	import { listDictionary, dictionaryUsage } from '#lib/api/catalogs.js';
	import { loadDictionaries } from '#lib/intake/ranking.js';
	import { ApiError, errorMessage } from '#lib/api/client.js';
	import { getClient } from '#lib/api/clients.js';
	import { listMasters } from '#lib/api/masters.js';
	import { getOrder } from '#lib/api/orders.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { pushRecent } from '#lib/app/recent.js';
	import { formatDate } from '#lib/format/date.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { closeEditor, OrderActions, unsavedText } from '#lib/orders/actions.svelte.js';
	import { createCardHistory } from '#lib/orders/card-history.svelte.js';
	import {
		createOrderEditor,
		watchOpenOrder,
		type OrderEditor
	} from '#lib/orders/editor.svelte.js';
	import { dispute } from '#lib/orders/dispute.svelte.js';
	import DeleteOrderButton from '#lib/orders/DeleteOrderButton.svelte';
	import { onOrderChanged } from '#lib/orders/events.js';
	import { createWarrantyCases } from '#lib/orders/warranty-cases.svelte.js';
	import { historyItems, statusTimeline } from '#lib/orders/history.js';
	import type { MasterList } from '#lib/orders/masters.js';
	import OrderComments from '#lib/orders/OrderComments.svelte';
	import OrderDialogs from '#lib/orders/OrderDialogs.svelte';
	import OrderFields from '#lib/orders/OrderFields.svelte';
	import OrderDates from '#lib/orders/OrderDates.svelte';
	import OrderStatusTimeline from '#lib/orders/OrderStatusTimeline.svelte';
	import OrderFiles from '#lib/orders/OrderFiles.svelte';
	import WorkFolder from '#lib/orders/WorkFolder.svelte';
	import {
		createOrderPayments,
		settlementHandler,
		paymentScope,
		type OrderPaymentsState
	} from '#lib/orders/payments.svelte.js';
	import OrderParts from '#lib/orders/OrderParts.svelte';
	import OrderPhotos from '#lib/orders/OrderPhotos.svelte';
	import { createOrderParts, type OrderPartsState } from '#lib/orders/parts.svelte.js';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import { createOrderMedia, type OrderMedia } from '#lib/orders/photos.svelte.js';
	import SaveIndicator from '#lib/orders/SaveIndicator.svelte';
	import { deviceOf } from '#lib/orders/view.js';
	import ChecklistButton from '#lib/checklists/ChecklistButton.svelte';
	import PrintMenu from '#lib/print/PrintMenu.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import DropdownMenu from '#lib/ui/DropdownMenu.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import StatusPicker from '#lib/ui/StatusPicker.svelte';
	import TabPane from '#lib/ui/TabPane.svelte';
	import Tabs from '#lib/ui/Tabs.svelte';
	import Timeline from '#lib/ui/Timeline.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';

	const t = ru.order;
	const c = ru.card;

	const param = $derived(page.params.id ?? '');
	const id = $derived(/^\d+$/.test(param) ? Number(param) : null);

	let editor = $state.raw<OrderEditor | null>(null);
	let client = $state.raw<Client | null>(null);
	/** The photos and files of the order shown. */
	let media = $state.raw<OrderMedia | null>(null);
	/** The parts written off into the order shown. */
	let parts = $state.raw<OrderPartsState | null>(null);
	let payments = $state.raw<OrderPaymentsState | null>(null);
	let loadError = $state<string | null>(null);
	let notFound = $state(false);
	let dictionaries = $state.raw<{
		masters: MasterList;
		warranty: string[];
		client_part: string[];
		work_done: string[];
		completeness: string[];
		condition: string[];
		device_type: string[];
		brand: string[];
		color: string[];
	}>({
		masters: null,
		warranty: [],
		client_part: [],
		work_done: [],
		completeness: [],
		condition: [],
		device_type: [],
		brand: [],
		color: []
	});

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
	const shownClient = $derived(client && order && client.id === order.client_id ? client : null);
	const pointName = $derived(
		order?.service_point_id == null
			? ''
			: (app.points.find((p) => p.id === order.service_point_id)?.name ?? '')
	);

	// The dictionaries of the fields, once per opening of the card: settings may have changed. The masters
	// on their own: dictionaries not read leave them, and the other way round.
	$effect(() => {
		const kinds = [
			'warranty',
			'client_part',
			'work_done',
			'device_type',
			'brand',
			'color',
			'completeness',
			'condition'
		] as const;
		let current = true;
		listMasters().then(
			(masters) => {
				if (current) dictionaries = { ...dictionaries, masters };
			},
			() => {
				// Not read: the chosen master keeps its name.
				if (current) dictionaries = { ...dictionaries, masters: 'failed' };
			}
		);
		void loadDictionaries(
			kinds,
			['completeness', 'condition'],
			{ list: (k) => listDictionary(k), usage: dictionaryUsage },
			(lists) => {
				if (current) dictionaries = { ...dictionaries, ...lists };
			}
		);
		return () => {
			current = false;
		};
	});

	let token = 0;
	$effect(() => {
		const n = id;
		untrack(() => void load(n));
	});
	// Leaving the card: an order still loading is not shown, the one shown saves what is typed.
	$effect(
		() => () =>
			untrack(() => {
				token += 1;
				swap(null);
			})
	);

	async function load(n: number | null) {
		const mine = ++token;
		if (editor && editor.order.id === n) return;
		swap(null);
		loadError = null;
		notFound = false;
		if (n === null) {
			notFound = true;
			return;
		}
		try {
			const o = await getOrder(n);
			if (mine !== token) return;
			swap(createOrderEditor(o));
			pushRecent(o.id);
			if (client?.id !== o.client_id) void loadClient(o.client_id);
		} catch (e) {
			if (mine !== token) return;
			if (e instanceof ApiError && e.status === 404) notFound = true;
			else loadError = errorMessage(e);
		}
	}

	async function loadClient(clientId: number) {
		try {
			const found = await getClient(clientId);
			if (
				editor?.order.client_id === clientId &&
				(client?.id !== clientId || found.version >= client.version)
			)
				client = found;
		} catch {
			// No right to see clients, or no connection: «Клиент № …» stays.
		}
	}

	function swap(next: OrderEditor | null) {
		tab = 'order';
		editingDatesInHeader = null;
		orderActions.finishReview();
		orderActions.warrantyOpen = false;
		orderActions.deleteOpen = false;
		const old = editor;
		editor = next;
		media?.detach();
		media = next ? createOrderMedia(next.order.id) : null;
		parts?.detach();
		parts = next ? createOrderParts(next.order.id) : null;
		void parts?.load();
		payments?.detach();
		payments = next
			? createOrderPayments(next.order.id, paymentScope, { editor: next, loadClient })
			: null;
		void payments?.load();
		// Another order or the screen left: what is typed is still saved.
		if (old) closeEditor(old);
	}

	// Changes made elsewhere in the program (an undo, a bulk action, the panel) reach the card.
	$effect(() => onOrderChanged((o) => editor?.receive(o)));
	$effect(() =>
		watchOpenOrder(
			editor,
			() => orderActions.issueOpen || orderActions.returnOpen || orderActions.warrantyOpen,
			{ loadClient, payments, parts }
		)
	);
	// The scanner or Ctrl K asking for this very order shows the card, not a panel over it.
	$effect(() => {
		const n = id;
		if (n !== null) return untrack(() => orderPanel.cardShows(n));
	});

	// The history follows every new version: a status picked here is in «Статусы и сроки» at once.
	const journal = createCardHistory();
	let journalHeight = $state(0);
	let journalContentHeight = $state(0);
	const journalOverflows = $derived(journalContentHeight > journalHeight);
	const version = $derived(order?.version);
	// A part written off or given back does not change the version, but it is an entry of the journal.
	const partsRevision = $derived(parts?.revision ?? 0);
	const paymentsRevision = $derived(payments?.revision ?? 0);
	$effect(() => {
		const n = order?.id;
		void version;
		void partsRevision;
		void paymentsRevision;
		if (n !== undefined) {
			latestCommentId(n);
			untrack(() => void journal.refresh(n));
		}
	});
	/** «Повторить» of the timeline: the history of the order shown; none while there is no order. */
	function retryTimeline() {
		if (order) void journal.refresh(order.id);
	}
	const timeline = $derived(order ? statusTimeline(journal.timeline, order) : []);
	const padding = $derived(display.phone ? 'sm' : 'md');
	const warrantyCases = createWarrantyCases(() => (order?.id === id ? order : null));

	let orderFields = $state<ReturnType<typeof OrderFields> | null>(null);
	function hasChanges(ed: OrderEditor) {
		// «Назад» и закрытие вкладки могут не снять фокус с поля до проверки правок.
		orderFields?.commitDeviceNotes();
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
	let warrantySection = $state<HTMLElement | null>(null);

	// На узком экране сначала открываем вкладку. Прямая ссылка может прийти до загрузки заказа.
	function openWarranty(e: MouseEvent) {
		if (e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || e.button !== 0) return;
		e.preventDefault();
		warrantyTarget = id;
	}

	$effect(() => {
		if (warrantyTarget === null || warrantyTarget !== id || order?.id !== id) return;
		tab = 'history';
		if (!warrantySection || (!warrantyCases.items && !warrantyCases.failed)) return;
		// Первая страница журнала задаёт высоту списка статусов над обращениями.
		if (!journal.failed && !journal.entries.length && journal.hasMore) return;
		const target = warrantySection;
		warrantyTarget = null;
		void tick().then(() => {
			if (!target.isConnected) return;
			target.focus({ preventScroll: true });
			target.scrollIntoView({ block: 'start' });
		});
	});
	$effect(() => {
		if (orderActions.reviewParts) tab = 'order';
	});
	const TABS = [
		{ value: 'order', label: c.order },
		{ value: 'history', label: c.history },
		{ value: 'files', label: c.files }
	];
	const docTitle = $derived(order ? `${t.title(order.id)} · ${deviceOf(order)}` : t.title(id ?? 0));
</script>

<svelte:head><title>{docTitle}</title></svelte:head>

{#snippet partsCard(ed: OrderEditor)}
	{#if parts && !orderActions.reviewParts}
		<Card {padding}>
			<OrderParts
				{parts}
				editor={ed}
				clientParts={dictionaries.client_part}
				pointId={ed.order.service_point_id}
				brand={ed.current.brand}
				model={ed.current.model}
			/>
		</Card>
	{/if}
{/snippet}

{#snippet fields(ed: OrderEditor)}
	{#key ed}
		{#if parts && orderActions.reviewParts}
			<OrderParts
				{parts}
				editor={ed}
				clientParts={dictionaries.client_part}
				pointId={ed.order.service_point_id}
				brand={ed.current.brand}
				model={ed.current.model}
				onreviewed={() => orderActions.finishReview()}
			/>
		{/if}
		<OrderFields
			editor={ed}
			bind:this={orderFields}
			order={ed.order}
			autosave={ed.autosave}
			onresolve={settlementHandler(ed)}
			payments={id === ed.order.id ? payments : null}
			client={shownClient}
			{dictionaries}
			readonly={!canEdit}
			editDevice
			idPrefix="order-card"
			{warrantyCases}
			onwarranty={openWarranty}
			partsTotal={parts?.total ?? 0}
			conflicts={ed.conflicts}
			flashed={ed.flashed}
			onkeep={(f) => ed.keep(f)}
			ontake={(f) => ed.take(f)}
			onflashend={(f) => ed.endFlash(f)}
		>
			{#snippet checklist()}
				{#if media}<ChecklistButton editor={ed} {media} readonly={!canEdit} />{/if}
			{/snippet}
			{#snippet comments()}
				<OrderComments orderId={ed.order.id} canPost={canEdit && id === ed.order.id} />
			{/snippet}
		</OrderFields>
		{#if !display.cardColumns}{@render partsCard(ed)}{/if}
	{/key}
{/snippet}

{#snippet cut()}
	{#if journal.timelineCut !== null}
		<p class="muted">{c.timelineCut(countLabel(journal.timelineCut, c.entryForms))}</p>
	{/if}
{/snippet}

{#snippet side(ed: OrderEditor)}
	<div class="side">
		<TabPane value="history" bare={display.cardColumns}>
			<div class="group">
				<div class="statuses">
					<Card {padding}>
						<Section title={c.statuses} icon={CalendarClock} region>
							{#if journal.failed}
								<p class="muted">{t.historyFailed}</p>
								<Button size="sm" aria-label={c.retryStatuses} onclick={retryTimeline}
									>{ru.common.retry}</Button
								>
							{:else}
								{#key ed}
									<OrderStatusTimeline
										editor={ed}
										editable={canEditDates}
										items={timeline}
										preview={3}
									/>
								{/key}
								{#if journal.timelineFailed}
									<p class="muted">{c.timelineFailed}</p>
									<div>
										<Button size="sm" onclick={retryTimeline}>{ru.common.retry}</Button>
									</div>
								{/if}
								{@render cut()}
							{/if}
						</Section>
					</Card>
				</div>
				<div class="warranty" id="warranty-cases" tabindex="-1" bind:this={warrantySection}>
					<Card {padding}>
						<Section
							title={c.warrantyCases}
							icon={ShieldCheck}
							help={ru.help.order.warrantyCases}
							region
						>
							{#if warrantyCases.failed}
								<p class="muted">{t.warrantyLoadFailed}</p>
								<div>
									<Button size="sm" aria-label={t.retryWarrantyCases} onclick={warrantyCases.retry}
										>{ru.common.retry}</Button
									>
								</div>
							{:else if !warrantyCases.items}
								<p class="muted">{ru.common.loading}</p>
							{:else if warrantyCases.items.length === 0}
								<p class="muted">
									{order?.device?.warranty_state
										? 'По этому ремонту повторных обращений пока нет'
										: c.noWarrantyCases}
								</p>
							{:else}
								<ul class="cases">
									{#each warrantyCases.items as w (w.order_id ?? -w.id)}
										<li>
											<time class="num muted" datetime={w.at}>{formatDate(w.at)}</time>
											<span
												>{#if w.order_id}
													<a href={resolve(`orders/${w.order_id}`)}>№ {w.order_id}</a>
													{#if w.warranty_state}
														· {ru.devices[w.warranty_state]}{/if}
													<br />
												{/if}{w.complaint}</span
											>
										</li>
									{/each}
								</ul>
							{/if}
						</Section>
					</Card>
				</div>
				<div class="journal">
					<Card {padding}>
						<Section title={c.changes} icon={History} region>
							{#if journal.failed}
								<p class="muted">{t.historyFailed}</p>
								<Button size="sm" aria-label={c.retryHistory} onclick={retryTimeline}
									>{ru.common.retry}</Button
								>
							{:else}
								<!-- Только длинный журнал получает фокус для прокрутки клавишами. -->
								<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
								<div
									class="journal-scroll"
									role="group"
									aria-label={c.changes}
									tabindex={journalOverflows ? 0 : undefined}
									bind:clientHeight={journalHeight}
								>
									<div class="journal-content" bind:offsetHeight={journalContentHeight}>
										<Timeline
											items={historyItems(journal.entries)}
											now={serverClock.now()}
											emptyText={t.historyEmpty}
										/>
										{#if journal.moreFailed}
											<p class="muted">{c.moreFailed}</p>
										{/if}
										{#if journal.hasMore}
											<div>
												<Button
													size="sm"
													busy={journal.loadingMore}
													onclick={() => void journal.more()}
													>{journal.moreFailed ? ru.common.retry : c.showMore}</Button
												>
											</div>
										{/if}
									</div>
								</div>
							{/if}
						</Section>
					</Card>
				</div>
			</div>
		</TabPane>
		<TabPane value="files" bare={display.cardColumns}>
			<div class="group">
				{#if parts && !orderActions.reviewParts && display.cardColumns}
					<div class="parts">{@render partsCard(ed)}</div>
				{/if}
				{#if media}
					<div class="photos">
						<Card {padding}>
							<Section title={c.photos} icon={Images} region>
								<OrderPhotos card {media} readonly={!canEdit} />
							</Section>
						</Card>
					</div>
					<div class="files">
						<Card {padding}>
							<Section title={c.files} icon={FolderOpen} region>
								{#key ed.order.id}
									<OrderFiles orderId={ed.order.id} {media} readonly={!canEdit} />
								{/key}
							</Section>
						</Card>
					</div>
				{/if}
			</div>
		</TabPane>
	</div>
{/snippet}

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
					<div class="layout" class:columns={display.cardColumns}>
						<TabPane value="order" bare={display.cardColumns}>
							<div class="fields">
								{#if !datesInHeader}{@render dates(editor)}{/if}
								{@render fields(editor)}
							</div>
						</TabPane>
						<div
							class="aside"
							role={display.cardColumns ? 'complementary' : undefined}
							aria-label={display.cardColumns ? c.history : undefined}
						>
							{@render side(editor)}
						</div>
					</div>
				</div>
			</div>
		</Tabs>
	{:else}
		<div class="frame body scroll">
			{#if notFound}
				<EmptyState title={c.notFound(param)} description={c.notFoundHint}>
					{#snippet actions()}
						<Button size="sm" href={resolve('orders')}>{ru.app.toOrders}</Button>
					{/snippet}
				</EmptyState>
			{:else if loadError}
				<Callout tone="danger" title={t.loadFailed}>
					{loadError}
					{#snippet actions()}
						<Button size="sm" onclick={() => void load(id)}>{ru.common.retry}</Button>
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
	.layout.columns {
		display: grid;
		grid-template-columns: minmax(0, 1.9fr) minmax(23rem, 1fr);
		align-items: start;
		gap: var(--gutter);
	}
	.fields,
	.side,
	.group {
		display: flex;
		flex-direction: column;
		gap: var(--gutter);
		min-width: 0;
	}
	.aside {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	/* Wide: the groups of the tabs melt into one column in the order of the sections. */
	.columns .group {
		display: contents;
	}
	.statuses {
		order: 1;
	}
	.parts {
		order: 2;
	}
	.photos {
		order: 3;
	}
	.files {
		order: 4;
	}
	.warranty {
		order: 5;
		border-radius: var(--radius-lg);
	}
	.journal {
		order: 6;
	}
	.journal-scroll {
		max-height: min(50cqh, 26rem);
		overflow-y: auto;
		scrollbar-gutter: stable;
		scroll-padding-block: var(--space-2);
		border-radius: var(--radius-xs);
	}
	.columns .journal-scroll[tabindex='0'] {
		overscroll-behavior-y: contain;
	}
	.journal-content {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding-inline-end: var(--space-2);
	}
	.journal-content > div {
		padding: var(--space-1);
	}
	.cases {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.cases li span {
		white-space: pre-wrap;
	}
	.cases li {
		display: flex;
		flex-direction: column;
		gap: var(--space-0-5);
		overflow-wrap: anywhere;
	}
	.muted {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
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
