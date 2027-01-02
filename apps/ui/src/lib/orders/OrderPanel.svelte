<!-- The order panel (spec 6.2, 6.12): opens over any screen of the program without darkening it. Edits save
     by themselves; moving to another order or closing waits until they are saved. On a phone it fills the
     screen, the status is a button and the bottom bar calls the client. -->
<script lang="ts">
	import { hasCommentDrafts } from './comment-drafts.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Camera from '@lucide/svelte/icons/camera';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Maximize2 from '@lucide/svelte/icons/maximize-2';
	import MapPin from '@lucide/svelte/icons/map-pin';
	import Phone from '@lucide/svelte/icons/phone';
	import { tick, untrack } from 'svelte';
	import { on } from 'svelte/events';
	import { beforeNavigate, goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { app } from '#lib/app/context.svelte.js';
	import { clientHref } from '#lib/clients/view.js';
	import { dialNumber } from '#lib/format/phone.js';
	import { ru } from '#lib/i18n/ru.js';
	import PrintMenu from '#lib/print/PrintMenu.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import SlideOver from '#lib/ui/SlideOver.svelte';
	import StatusPicker from '#lib/ui/StatusPicker.svelte';
	import { OrderActions } from './actions.svelte.js';
	import { plainClick } from '#lib/app/plain-click.js';
	import { createOpenOrder } from './open-order.svelte.js';
	import { dispute } from './dispute.svelte.js';
	import DeleteOrderButton from './DeleteOrderButton.svelte';
	import OrderDates from './OrderDates.svelte';
	import OrderDialogs from './OrderDialogs.svelte';
	import { orderPanel } from './panel.svelte.js';
	import { sessionGuard } from './write-context.js';
	import { errorMessage } from '#lib/api/client.js';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { menuDocuments, savePdf } from '#lib/print/print.svelte.js';
	import { limitPhotos } from './photos.svelte.js';
	import SaveIndicator from './SaveIndicator.svelte';
	import WorkFolder from './WorkFolder.svelte';
	import { deviceOf } from './view.js';

	import Minimize2 from '@lucide/svelte/icons/minimize-2';
	import ListFilter from '@lucide/svelte/icons/list-filter';
	import OrderWorkspace from './OrderWorkspace.svelte';
	import { createOrderDictionaries } from './order-dictionaries.svelte.js';
	import { orderPanelLayout } from './panel-layout.js';
	import Tabs from '#lib/ui/Tabs.svelte';
	const t = ru.order;
	let workspace = $state<ReturnType<typeof OrderWorkspace> | null>(null);
	const expanded = $derived(orderPanel.expanded);
	const layout = $derived(orderPanelLayout(display.value.layoutWidth, expanded));
	const catalogs = createOrderDictionaries(() => orderPanel.id !== null);
	const dictionaries = $derived(catalogs.value);

	const opened = createOpenOrder({
		busy: () => orderActions.issueOpen || orderActions.returnOpen || orderActions.warrantyOpen,
		keepPrevious: true,
		onswap() {
			orderActions.finishReview();
			orderActions.returnOpen = false;
			orderActions.warrantyOpen = false;
		},
		async onopen(current) {
			await tick();
			if (orderPanel.id === current.id) await restoreFocus();
		}
	});
	const editor = $derived(opened.editor);
	const shownClient = $derived(opened.client);
	const media = $derived(opened.media);
	const parts = $derived(opened.parts);
	const payments = $derived(opened.payments);
	let cameraInput = $state<HTMLInputElement | null>(null);
	let body = $state<HTMLElement | null>(null);
	/** The field that had focus when the panel moved on: the same field of the next order gets it. */
	let refocusId: string | null = null;

	/** Status, «Выдать», «Вернуть в работу», «Принять по гарантии» of the order shown. */
	const orderActions = new OrderActions(
		() => editor,
		() => payments,
		(id) => orderPanel.open(id)
	);
	const order = $derived(editor?.order ?? null);
	const status = $derived(orderActions.status);
	const issued = $derived(orderActions.issued);
	const canEdit = $derived(orderActions.canEdit);
	const pointName = $derived(
		order?.service_point_id == null
			? ''
			: (app.points.find((p) => p.id === order.service_point_id)?.name ?? '')
	);

	const mainPhone = $derived(shownClient?.phones[0]?.phone ?? '');
	const title = $derived(
		order === null
			? t.title(orderPanel.id ?? 0)
			: display.phone
				? t.title(order.id)
				: `${t.title(order.id)} · ${deviceOf({ brand: order.brand, model: order.model === '-' ? '' : order.model, device_type: order.device_type })}`
	);
	const warranty = $derived(orderActions.canAcceptWarranty && orderPanel.id === order?.id);
	const inlineWarranty = $derived(!display.phone && layout.width >= 620);
	const saveProblem = $derived(
		editor?.lost || editor?.saveState === 'error' || editor?.saveState === 'conflict'
	);

	$effect(() => {
		const id = orderPanel.warrantyFor;
		if (id === null || order?.id !== id || orderPanel.id !== id) return;
		orderPanel.warrantyFor = null;
		if (orderActions.canAcceptWarranty) orderActions.warrantyOpen = true;
	});

	// Действие привязано к одному открытию. Пока грузится заказ, на экране может быть прежний.
	$effect(() => {
		const action = orderPanel.action;
		const current = editor;
		const section = workspace;
		if (!action || !section || !current || current.order.id !== orderPanel.id) return;
		if ((action.kind === 'pay' || action.kind === 'prepay') && (!payments || payments.loading))
			return;
		const sameOpening = orderPanel.actionGuard();
		const sameSession = sessionGuard();
		const active = () =>
			sameOpening() &&
			sameSession() &&
			current === editor &&
			current.order.id === orderPanel.id &&
			section === workspace;
		orderPanel.action = null;
		void tick()
			.then(async () => {
				if (!active()) return;
				const record = current.order;
				switch (action.kind) {
					case 'issue':
						orderActions.openIssue();
						break;
					case 'warranty':
						if (orderActions.canAcceptWarranty) orderActions.warrantyOpen = true;
						break;
					case 'resume':
						if (issued && canEdit && !orderActions.boughtOut) orderActions.returnOpen = true;
						break;
					case 'delete':
						if (orderActions.canDelete) orderActions.deleteOpen = true;
						break;
					case 'status':
						if (
							!canEdit ||
							issued ||
							orderActions.boughtOut ||
							action.version !== record.version ||
							!orderActions.pickable.some((s) => s.id === action.statusId && !s.archived)
						) {
							toast.show({ message: t.statusMoved, tone: 'danger' });
							return;
						}
						await orderActions.pickStatus(action.statusId, record.status_id, {
							expectedVersion: action.version,
							active
						});
						break;
					case 'print':
					case 'preview':
					case 'pdf': {
						const kinds = menuDocuments(
							record.issued_at !== null || !!record.device?.warranty_state,
							orderActions.boughtOut
						);
						if (!kinds.includes(action.document)) return;
						if (action.kind === 'print')
							await orderActions.print(action.document, undefined, active);
						else if (action.kind === 'preview')
							await orderActions.preview(action.document, kinds, undefined, active);
						else if ((await current.flush()) && active())
							await savePdf(action.document, { orderId: record.id });
						break;
					}
					default:
						section.showSection(action.kind);
				}
			})
			.catch((e) => {
				if (current === editor) toast.show({ message: errorMessage(e), tone: 'danger' });
			});
	});

	$effect(() => {
		const id = orderPanel.id;
		untrack(() => void load(id));
	});

	async function load(id: number | null) {
		orderActions.deleteOpen = false;
		if (id === null) refocusId = null;
		await opened.open(id);
		if (orderPanel.id === id && (opened.loadError || opened.notFound)) orderPanel.cancelAction();
	}

	function retry() {
		orderPanel.cancelAction();
		void load(orderPanel.id);
	}

	async function restoreFocus() {
		const id = refocusId;
		refocusId = null;
		const el = id ? document.getElementById(id) : null;
		if (!(el instanceof HTMLElement) || !body?.contains(el)) return;
		el.focus({ preventScroll: true });
		await tick();
		if (el instanceof HTMLTextAreaElement || el instanceof HTMLInputElement) {
			const end = el.value.length;
			el.setSelectionRange(end, end);
		}
	}

	// Moving on and closing wait until the edits are saved; if they cannot be, the panel stays.
	$effect(() =>
		orderPanel.guard(async () => {
			const ed = editor;
			if (!ed) return true;
			workspace?.commitDeviceNotes();
			const active = document.activeElement;
			const ok = await ed.leave(() => dispute.ask(ed.order.id));
			if (ok && active instanceof HTMLElement && active.id && body?.contains(active)) {
				refocusId = active.id;
			}
			return ok;
		})
	);

	// Keep the list live. Only a click on the background itself can dismiss the top panel.
	$effect(() => {
		if (!body || orderPanel.id === null || expanded || display.phone) return;
		if (layers.topKind !== 'panel' || !layers.takesInput(body)) return;

		// A popup can disappear between pointerdown and click. Both must belong to this panel.
		let press: PointerEvent | null = null;
		function startPress(e: PointerEvent) {
			press = null;
			const target = e.target;
			if (!e.isPrimary || !plainClick(e) || !(target instanceof HTMLElement)) return;
			if (target.closest('[role="dialog"]')) return;
			if (target.matches('main, main > div:not([role]), main [role="grid"], nav')) press = e;
		}
		// Once a drag begins, returning to the starting point cannot turn it back into a click.
		function cancelDrag(e: MouseEvent) {
			if (press && Math.hypot(e.clientX - press.clientX, e.clientY - press.clientY) > 5) {
				press = null;
			}
		}
		const offPress = on(window, 'pointerdown', startPress, { capture: true });
		const offMove = on(window, 'pointermove', cancelDrag, { capture: true });
		const offClick = on(window, 'click', (e) => {
			cancelDrag(e);
			const start = press;
			press = null;
			if (!start || e.defaultPrevented || !plainClick(e) || start.target !== e.target) return;
			void orderPanel.close();
		});
		return () => {
			offPress();
			offMove();
			offClick();
		};
	});

	// Closing or reloading the tab while edits wait or failed gets the browser's own question.
	beforeNavigate((nav) => {
		orderPanel.cancelAction();
		if (nav.willUnload) workspace?.commitDeviceNotes();
		if (nav.willUnload && (editor?.unsaved || hasCommentDrafts())) nav.cancel();
	});

	async function openCard() {
		const id = order?.id;
		if (id !== undefined && (await orderPanel.close())) await goto(resolve(`orders/${id}`));
	}

	/** «открыть» at the client: the panel saves and closes, then «Клиенты» shows the client. */
	async function openClient(e: MouseEvent) {
		if (!plainClick(e)) return;
		e.preventDefault();
		const id = order?.client_id;
		if (id === undefined) return;
		if (!(await orderPanel.close())) return;
		await goto(resolve(clientHref(id)));
	}

	/**
	 * «← к клиенту» of an order opened from a client's panel: this panel closes, the client's is under it;
	 * from anywhere else the address leads there.
	 */
	async function goBack(e: MouseEvent) {
		const href = orderPanel.back?.href;
		if (!href || !plainClick(e)) return;
		e.preventDefault();
		if (!(await orderPanel.close())) return;
		const target = new URL(href, location.href);
		if (target.pathname + target.search === location.pathname + location.search) return;
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved by whoever opened the panel
		await goto(href);
	}

	// «Выдать»: Ctrl/⌘+Enter from the panel; its act: Ctrl/⌘P.
	$effect(() => orderActions.issueShortcut());
	$effect(() => orderActions.printShortcut());

	const menu = $derived<MenuItem[]>([
		...orderActions.menuItems,
		...(!issued && display.phone && canEdit && !orderActions.pendingWarranty
			? [{ label: t.issueMenu, onselect: () => orderActions.openIssue() }]
			: []),
		...(display.phone ? [{ label: t.openCard, onselect: () => void openCard() }] : []),
		...(display.phone && order?.id === orderPanel.id ? orderActions.deleteMenuItems : [])
	]);
	const sections = [
		t.client,
		t.repair,
		t.money,
		t.device,
		t.service,
		ru.card.statuses,
		ru.orderParts.title,
		ru.card.files,
		ru.card.photos,
		ru.card.warrantyCases,
		ru.card.changes
	].map((label) => ({
		label,
		onselect: () => {
			requestAnimationFrame(() => {
				const target = Array.from(
					body?.querySelectorAll<HTMLElement>('[data-order-section]') ?? []
				).find((node) => node.dataset.orderSection === label);
				if (target) {
					target.tabIndex = -1;
					target.focus({ preventScroll: true });
					target.scrollIntoView({ block: 'start' });
				}
			});
		}
	}));
</script>

{#snippet moreMenu(variant: 'ghost' | 'secondary')}
	<DropdownMenu items={menu} label={t.moreActions}>
		{#snippet trigger(props)}
			<IconButton {...props} label={t.moreActions} icon={Ellipsis} {variant} />
		{/snippet}
	</DropdownMenu>
{/snippet}

{#snippet printMenu(o: NonNullable<typeof order>, compact: boolean)}
	<PrintMenu
		intakeCheck={!!o.checklist}
		outgoingCheck={!!o.outgoing_checklist}
		oncheck={(stage) => void orderActions.preview('intake_act', ['intake_act'], stage)}
		{issued}
		boughtOut={orderActions.boughtOut}
		wasIssued={o.issued_at !== null || !!o.device?.warranty_state}
		{compact}
		variant={compact ? 'ghost' : 'secondary'}
		onprint={(kind, copies) => void orderActions.print(kind, copies)}
		onpreview={(kind, kinds) => void orderActions.preview(kind, kinds)}
	/>
{/snippet}

{#snippet statusPicker()}
	<StatusPicker
		compact
		singleRow
		statuses={orderActions.pickable}
		value={orderActions.statusValue}
		disabled={issued || !canEdit || !editor}
		onchange={(id, previous) => void orderActions.pickStatus(id, previous)}
	/>
{/snippet}

{#snippet acceptWarranty()}
	<Button size="sm" variant="primary" onclick={() => (orderActions.warrantyOpen = true)}
		>{t.warrantyCase}</Button
	>
{/snippet}

<SlideOver
	grouped
	width={layout.width / 16}
	{expanded}
	bind:open={() => orderPanel.id !== null, (v) => !v && void orderPanel.close()}
	{title}
	onprev={orderPanel.hasNext(-1) ? () => orderPanel.next(-1) : undefined}
	onnext={orderPanel.hasNext(1) ? () => orderPanel.next(1) : undefined}
>
	{#snippet titleExtra()}
		{#if editor}
			<div class="meta num" class:inline={!display.phone}>
				{#key editor}
					<OrderDates
						{editor}
						{issued}
						{pointName}
						compact={!display.phone}
						iconOnly={layout.width < (warranty ? 740 : 620)}
						editable={canEdit && app.can('order_dates_edit')}
					/>
				{/key}
				{#if warranty && inlineWarranty}
					{@render acceptWarranty()}
				{:else if pointName && display.phone}
					<span aria-hidden="true">·</span><span>{pointName}</span>
				{:else if pointName && layout.width >= 690}
					<span class="point" title={pointName}
						><MapPin size={14} aria-hidden="true" /><span>{pointName}</span></span
					>
				{/if}
				{#if display.phone || !saveProblem}
					<span class="save-state"
						><SaveIndicator
							{editor}
							compact={!display.phone && (layout.width < 660 || warranty)}
						/></span
					>
				{/if}
			</div>
		{/if}
	{/snippet}
	{#snippet actions()}
		{#if order && orderPanel.id === order.id && media}
			{#key order.id}
				<WorkFolder kind="order" id={order.id} {order} client={shownClient} {media} />
			{/key}
		{/if}
		{#if display.phone}
			{#if order}{@render printMenu(order, true)}{/if}
			{@render moreMenu('ghost')}
		{:else if order}
			<span class="divider" aria-hidden="true"></span>
			<IconButton
				label={expanded ? t.collapsePanel : t.expandPanel}
				icon={expanded ? Minimize2 : Maximize2}
				onclick={() => (orderPanel.expanded = !expanded)}
			/>
		{/if}
	{/snippet}
	{#snippet header()}
		{#if orderPanel.back}
			<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved by whoever opened the panel -->
			<a class="back" href={orderPanel.back.href} onclick={goBack}>{orderPanel.back.label}</a>
		{/if}
		{#if order}
			{#if !display.phone}
				{@render statusPicker()}
				{#if editor && saveProblem}
					<div class="meta"><SaveIndicator {editor} /></div>
				{/if}
			{/if}
			{#if warranty && !inlineWarranty}{@render acceptWarranty()}{/if}
		{/if}
	{/snippet}

	<div class="content" bind:this={body}>
		{#if editor}
			{#if editor.order.deleted_at}<Callout tone="warning">{t.deletedReadOnly}</Callout>{/if}
			{#key editor}<Tabs value="order" items={[]} hideList>
					<OrderWorkspace
						bind:this={workspace}
						{editor}
						{opened}
						id={orderPanel.id}
						{dictionaries}
						{orderActions}
						columns={layout.columns}
						onopenclient={openClient}
					/>
				</Tabs>{/key}
		{:else if opened.notFound}
			<Callout tone="danger" title={ru.card.notFound(String(orderPanel.id))}>
				{ru.card.notFoundHint}
			</Callout>
		{:else if opened.loadError}
			<Callout tone="danger" title={t.loadFailed}>
				{opened.loadError}
				{#snippet actions()}
					<Button size="sm" onclick={retry}>{ru.common.retry}</Button>
				{/snippet}
			</Callout>
		{:else}
			<div class="loading" aria-busy="true">
				<Skeleton height="1.25rem" width="60%" />
				<Skeleton height="4rem" />
				<Skeleton height="4rem" />
				<Skeleton height="2.5rem" width="80%" />
			</div>
		{/if}
	</div>

	{#snippet footer()}
		{#if display.phone}
			{#if mainPhone}
				<Button
					size="sm"
					href="tel:{dialNumber(mainPhone, shownClient?.phones[0]?.country)}"
					icon={Phone}>{t.call}</Button
				>
			{/if}
			{#if media && canEdit}
				<Button
					size="sm"
					icon={Camera}
					aria-label={ru.mobilePhotos.take}
					onclick={() => cameraInput?.click()}>{ru.media.photoButton}</Button
				>
				<input
					bind:this={cameraInput}
					type="file"
					hidden
					accept="image/*"
					capture="environment"
					onchange={(e) => {
						if (media) void media.add(limitPhotos(Array.from(e.currentTarget.files ?? [])));
						e.currentTarget.value = '';
					}}
				/>
			{/if}
			<span class="grow"></span>
			{@render statusPicker()}
		{:else}
			{#if editor}
				<DropdownMenu items={sections} label={t.sections}>
					{#snippet trigger(props)}
						{#if layout.width < 560}
							<IconButton {...props} icon={ListFilter} label={t.sections} variant="secondary" />
						{:else}
							<Button {...props} icon={ListFilter}>{t.sections}</Button>
						{/if}
					{/snippet}
				</DropdownMenu>
			{/if}
			{#if menu.length}{@render moreMenu('secondary')}{/if}
			{#if order}{@render printMenu(order, false)}{/if}
			{#if order?.id === orderPanel.id && orderActions.canDelete}
				<DeleteOrderButton onclick={() => (orderActions.deleteOpen = true)} />
			{/if}
			<span class="grow"></span>
			{#if order && !issued}
				<Button
					variant={status?.kind === 'ready' ? 'primary' : 'secondary'}
					shortcut="Mod+Enter"
					disabled={!canEdit || orderActions.pendingWarranty}
					onclick={() => orderActions.openIssue()}>{t.issue}</Button
				>
			{/if}
		{/if}
	{/snippet}
</SlideOver>

<OrderDialogs
	actions={orderActions}
	{dictionaries}
	{parts}
	client={shownClient}
	ondeleted={() => void orderPanel.close()}
/>

<style>
	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1-5);
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	/* При смене «Сохраняю…» на «✓ Сохранено» поля под шапкой остаются на месте. */
	.save-state {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1-5);
		min-inline-size: 8em;
		min-block-size: 1lh;
	}
	.inline {
		flex: 1 0 auto;
		min-width: 0;
		flex-wrap: nowrap;
		white-space: nowrap;
	}
	.divider,
	.inline::before {
		content: '';
		height: 1rem;
		border-inline-start: 1px solid var(--border);
		margin-inline: var(--space-1);
	}
	.inline .save-state {
		min-inline-size: 0;
		flex-wrap: nowrap;
	}
	@media (pointer: coarse) {
		.divider,
		.inline::before {
			display: none;
		}
	}
	.point {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		flex: 1 1 0;
		width: 0;
		overflow: hidden;
	}
	.point span {
		text-overflow: ellipsis;
		overflow: hidden;
	}
	.content {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.back {
		align-self: flex-start;
		color: var(--accent);
		font-size: var(--text-sm);
		text-decoration: none;
	}
	.back:hover {
		text-decoration: underline;
	}
	.loading {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.grow {
		flex: 1;
	}
</style>
