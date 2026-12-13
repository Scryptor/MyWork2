<!-- The full order card (spec 6.3): the fields on the left, statuses, warranty cases and the whole
     history on the right; narrower than 1024px the two are tabs. Edits save by themselves as in the
     panel; the status, «Выдать» and ⋯ are the panel's too. -->
<script lang="ts">
	import { latestCommentId } from '#lib/orders/comment-drafts.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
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
	import { onOrderChanged } from '#lib/orders/events.js';
	import { createWarrantyCases } from '#lib/orders/warranty-cases.svelte.js';
	import { historyItems, statusTimeline } from '#lib/orders/history.js';
	import type { MasterList } from '#lib/orders/masters.js';
	import OrderComments from '#lib/orders/OrderComments.svelte';
	import OrderDialogs from '#lib/orders/OrderDialogs.svelte';
	import OrderFields from '#lib/orders/OrderFields.svelte';
	import OrderDates from '#lib/orders/OrderDates.svelte';
	import OrderFiles from '#lib/orders/OrderFiles.svelte';
	import WorkFolder from '#lib/orders/WorkFolder.svelte';
	import { createOrderPayments, type OrderPaymentsState } from '#lib/orders/payments.svelte.js';
	import OrderParts from '#lib/orders/OrderParts.svelte';
	import OrderPhotos from '#lib/orders/OrderPhotos.svelte';
	import { createOrderParts, type OrderPartsState } from '#lib/orders/parts.svelte.js';
	import { orderPanel } from '#lib/orders/panel.svelte.js';
	import { createOrderMedia, type OrderMedia } from '#lib/orders/photos.svelte.js';
	import SaveIndicator from '#lib/orders/SaveIndicator.svelte';
	import { deviceOf } from '#lib/orders/view.js';
	import PrintMenu from '#lib/print/PrintMenu.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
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
		work_done: string[];
		completeness: string[];
		condition: string[];
		device_type: string[];
		brand: string[];
		color: string[];
	}>({
		masters: null,
		warranty: [],
		work_done: [],
		completeness: [],
		condition: [],
		device_type: [],
		brand: [],
		color: []
	});

	const orderActions = new OrderActions(
		() => editor,
		() => payments
	);
	const order = $derived(editor?.order ?? null);
	const issued = $derived(orderActions.issued);
	const canEdit = $derived(orderActions.canEdit);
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
		orderActions.finishReview();
		orderActions.warrantyOpen = false;
		const old = editor;
		editor = next;
		media?.detach();
		media = next ? createOrderMedia(next.order.id) : null;
		parts?.detach();
		parts = next ? createOrderParts(next.order.id) : null;
		void parts?.load();
		payments?.detach();
		payments = next ? createOrderPayments(next.order.id) : null;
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
	const timeline = $derived(statusTimeline(journal.timeline));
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
	let warrantyTarget = $state<number | null>(null);
	let warrantySection = $state<HTMLElement | null>(null);

	// На узком экране сначала открываем вкладку. Прямая ссылка может прийти до загрузки заказа.
	function openWarranty(e: MouseEvent) {
		if (e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || e.button !== 0) return;
		warrantyTarget = id;
	}

	$effect(() => {
		if (warrantyTarget === null || warrantyTarget !== id || order?.id !== id) return;
		tab = 'history';
		if (!warrantySection || (!warrantyCases.items && !warrantyCases.failed)) return;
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

{#snippet fields(ed: OrderEditor)}
	{#key ed}
		{#if parts && orderActions.reviewParts}
			<OrderParts
				{parts}
				pointId={ed.order.service_point_id}
				onreviewed={() => orderActions.finishReview()}
			/>
		{/if}
		<OrderFields
			bind:this={orderFields}
			order={ed.order}
			autosave={ed.autosave}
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
		/>
		<OrderComments
			orderId={ed.order.id}
			canPost={canEdit && !ed.order.deleted_at && id === ed.order.id}
		/>
		<!-- One column (narrow): «Запчасти» sit in the main tab, by the «Расходы» they explain. -->
		{#if parts && !orderActions.reviewParts && !display.cardColumns}
			<OrderParts
				{parts}
				pointId={ed.order.service_point_id}
				orderDeleted={ed.order.deleted_at !== null}
			/>
		{/if}
	{/key}
{/snippet}

{#snippet cut()}
	{#if journal.timelineCut !== null}
		<p class="muted">{c.timelineCut(countLabel(journal.timelineCut, c.entryForms))}</p>
	{/if}
{/snippet}

{#snippet side()}
	<div class="side">
		<TabPane value="history" bare={display.cardColumns}>
			<div class="group">
				<div class="s1">
					<Section title={c.statuses} region>
						{#if journal.failed}
							<p class="muted">{t.historyFailed}</p>
						{:else}
							<Timeline items={timeline} now={serverClock.now()} emptyText={t.historyEmpty} />
							{#if journal.timelineFailed}
								<p class="muted">{c.timelineFailed}</p>
								<div>
									<Button size="sm" onclick={retryTimeline}>{ru.common.retry}</Button>
								</div>
							{/if}
							{@render cut()}
						{/if}
					</Section>
				</div>
				<div class="s5" id="warranty-cases" tabindex="-1" bind:this={warrantySection}>
					<Section title={c.warrantyCases} help={ru.help.order.warrantyCases} region>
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
							<p class="muted">{c.noWarrantyCases}</p>
						{:else}
							<ul class="cases">
								{#each warrantyCases.items as w (w.id)}
									<li>
										<time class="num muted" datetime={w.at}>{formatDate(w.at)}</time>
										<span>{w.complaint}</span>
									</li>
								{/each}
							</ul>
						{/if}
					</Section>
				</div>
				<div class="s6">
					<Section title={c.changes} region>
						{#if journal.failed}
							<p class="muted">{t.historyFailed}</p>
						{:else}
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
									<Button size="sm" busy={journal.loadingMore} onclick={() => void journal.more()}
										>{journal.moreFailed ? ru.common.retry : c.showMore}</Button
									>
								</div>
							{/if}
						{/if}
					</Section>
				</div>
			</div>
		</TabPane>
		<TabPane value="files" bare={display.cardColumns}>
			<div class="group">
				{#if parts && order && !orderActions.reviewParts && display.cardColumns}
					<div class="s2">
						<OrderParts
							{parts}
							pointId={order.service_point_id}
							orderDeleted={order.deleted_at !== null}
						/>
					</div>
				{/if}
				{#if media}
					<div class="s3">
						<Section title={c.photos} region>
							<OrderPhotos {media} readonly={!canEdit} />
						</Section>
					</div>
					<div class="s4">
						<Section title={c.files} region>
							{#if order}
								{#key order.id}
									<OrderFiles orderId={order.id} {media} readonly={!canEdit} />
								{/key}
							{/if}
						</Section>
					</div>
				{/if}
			</div>
		</TabPane>
	</div>
{/snippet}

<div class="card">
	<header class="head">
		<div class="title">
			<div class="identity">
				<IconButton label={ru.common.back} icon={ArrowLeft} onclick={back} />
				<h1 class="num">{t.title(order?.id ?? id ?? 0)}</h1>
				{#if order}<span class="device">{deviceOf(order)}</span>{/if}
			</div>
			{#if order}
				{#if media}
					{#key order.id}
						<WorkFolder kind="order" id={order.id} {order} client={shownClient} {media} full />
					{/key}
				{/if}
				<div class="actions">
					{#if !issued}
						<Button
							variant={orderActions.status?.kind === 'ready' ? 'primary' : 'secondary'}
							shortcut={display.phone ? undefined : 'Mod+Enter'}
							disabled={!canEdit}
							onclick={() => orderActions.openIssue()}>{t.issue}</Button
						>
					{/if}
					<PrintMenu
						{issued}
						wasIssued={order.issued_at !== null}
						compact={display.phone}
						onprint={(kind) => void orderActions.print(kind)}
						onpreview={(kind, kinds) => void orderActions.preview(kind, kinds)}
					/>
					{#if orderActions.menuItems.length > 0}
						<DropdownMenu items={orderActions.menuItems} label={t.moreActions}>
							{#snippet trigger(props)}
								<IconButton {...props} label={t.moreActions} icon={Ellipsis} variant="secondary" />
							{/snippet}
						</DropdownMenu>
					{/if}
				</div>
			{/if}
		</div>
		{#if order && editor}
			<p class="meta num">
				{#if issued && canEdit && !order.deleted_at}
					<Button size="sm" variant="primary" onclick={() => (orderActions.warrantyOpen = true)}
						>{t.warrantyCase}</Button
					>
				{/if}
				{#key editor}
					<OrderDates
						{editor}
						{issued}
						editable={canEdit && app.can('order_dates_edit') && !order.deleted_at}
					/>
				{/key}
				{#if pointName}<span aria-hidden="true">·</span><span>{pointName}</span>{/if}
				<SaveIndicator {editor} />
			</p>
			<StatusPicker
				statuses={orderActions.pickable}
				value={orderActions.statusValue}
				disabled={issued || !canEdit}
				onchange={(next, previous) => void orderActions.pickStatus(next, previous)}
			/>
		{/if}
	</header>

	{#if editor}
		<!-- One markup for any width: the card is not rebuilt (nor the focus lost) when the window
		     crosses 1024px; only the tab list and the tab semantics of the panes change. -->
		<Tabs bind:value={tab} items={TABS} hideList={display.cardColumns}>
			<div class="layout" class:columns={display.cardColumns}>
				<TabPane value="order" bare={display.cardColumns}>
					<div class="fields">{@render fields(editor)}</div>
				</TabPane>
				<div
					class="aside"
					role={display.cardColumns ? 'complementary' : undefined}
					aria-label={display.cardColumns ? c.history : undefined}
				>
					{@render side()}
				</div>
			</div>
		</Tabs>
	{:else if notFound}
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

<OrderDialogs actions={orderActions} {dictionaries} />

<style>
	.card {
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		max-width: 80rem;
		margin: 0 auto;
		padding: var(--space-4) var(--space-6) var(--space-10);
	}
	.head {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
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
	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1-5);
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.layout.columns {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(18rem, 26rem);
		align-items: start;
		gap: var(--space-8);
	}
	.fields,
	.side,
	.group {
		display: flex;
		flex-direction: column;
		gap: var(--space-6);
	}
	/* Wide: the groups of the tabs melt into one column in the order of the sections. */
	.columns .group {
		display: contents;
	}
	.s1 {
		order: 1;
	}
	.s2 {
		order: 2;
	}
	.s3 {
		order: 3;
	}
	.s4 {
		order: 4;
	}
	.s5 {
		order: 5;
		scroll-margin-block-start: var(--space-4);
	}
	.s6 {
		order: 6;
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
	:global([data-width='xs']) .card {
		padding: var(--space-3) var(--space-3) var(--space-8);
	}
	:global([data-width='xs']) .title {
		flex-wrap: wrap;
	}
	:global([data-width='xs']) .actions {
		flex-basis: 100%;
		justify-content: flex-end;
		flex-wrap: wrap;
	}
</style>
