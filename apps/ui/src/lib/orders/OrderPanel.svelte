<!-- The order panel (spec 6.2, 6.12): opens over any screen of the program without darkening it. Edits save
     by themselves; moving to another order or closing waits until they are saved. On a phone it fills the
     screen, the status is a button and the bottom bar calls the client. -->
<script lang="ts">
	import { hasCommentDrafts } from './comment-drafts.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Camera from '@lucide/svelte/icons/camera';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Maximize2 from '@lucide/svelte/icons/maximize-2';
	import Phone from '@lucide/svelte/icons/phone';
	import { tick, untrack } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { listDictionary } from '#lib/api/catalogs.js';
	import { listMasters } from '#lib/api/masters.js';
	import { app } from '#lib/app/context.svelte.js';
	import { clientHref } from '#lib/clients/view.js';
	import { dialNumber } from '#lib/format/phone.js';
	import { ru } from '#lib/i18n/ru.js';
	import ChecklistButton from '#lib/checklists/ChecklistButton.svelte';
	import OrderDiagnostics from '#lib/diagnostics/OrderDiagnostics.svelte';
	import PrintMenu from '#lib/print/PrintMenu.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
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
	import type { MasterList } from './masters.js';
	import OrderComments from './OrderComments.svelte';
	import OrderDates from './OrderDates.svelte';
	import OrderDialogs from './OrderDialogs.svelte';
	import { createWarrantyCases } from './warranty-cases.svelte.js';
	import OrderFields from './OrderFields.svelte';
	import OrderHistory from './OrderHistory.svelte';
	import { settlementHandler } from './payments.svelte.js';
	import OrderParts from './OrderParts.svelte';
	import OrderPhotos from './OrderPhotos.svelte';
	import { orderPanel } from './panel.svelte.js';
	import { limitPhotos } from './photos.svelte.js';
	import SaveIndicator from './SaveIndicator.svelte';
	import WorkFolder from './WorkFolder.svelte';
	import { deviceOf } from './view.js';

	const t = ru.order;

	const opened = createOpenOrder({
		busy: () => orderActions.issueOpen || orderActions.returnOpen || orderActions.warrantyOpen,
		keepPrevious: true,
		onswap() {
			orderActions.finishReview();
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
	let dictionaries = $state.raw<{
		masters: MasterList;
		warranty: string[];
		work_done: string[];
		client_part: string[];
	}>({
		masters: null,
		client_part: [],
		work_done: [],
		warranty: []
	});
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
	const warrantyCases = createWarrantyCases(() => (orderPanel.id === order?.id ? order : null));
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
				: `${t.title(order.id)} · ${deviceOf(order)}`
	);

	// The masters and the dictionary «Гарантия», asked again at every opening: settings may have changed.
	// Each on its own: one not read leaves the other.
	const isOpen = $derived(orderPanel.id !== null);
	$effect(() => {
		if (!isOpen) return;
		let current = true;
		listMasters().then(
			(masters) => {
				if (current) dictionaries = { ...dictionaries, masters };
			},
			() => {
				// Not read: the chosen master keeps its name (an earlier list stays).
				if (current && dictionaries.masters === null)
					dictionaries = { ...dictionaries, masters: 'failed' };
			}
		);
		for (const kind of ['warranty', 'work_done', 'client_part'] as const) {
			void listDictionary(kind)
				.then((items) => {
					if (current) dictionaries = { ...dictionaries, [kind]: items.map((d) => d.value) };
				})
				.catch(() => {
					// При недоступном справочнике остаётся ручной ввод.
				});
		}
		return () => {
			current = false;
		};
	});

	$effect(() => {
		const id = orderPanel.warrantyFor;
		if (id === null || order?.id !== id || orderPanel.id !== id) return;
		orderPanel.warrantyFor = null;
		if (orderActions.canAcceptWarranty) orderActions.warrantyOpen = true;
	});

	$effect(() => {
		const id = orderPanel.id;
		untrack(() => void load(id));
	});

	function load(id: number | null) {
		orderActions.deleteOpen = false;
		if (id === null) refocusId = null;
		return opened.open(id);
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
			const active = document.activeElement;
			const ok = await ed.leave(() => dispute.ask(ed.order.id));
			if (ok && active instanceof HTMLElement && active.id && body?.contains(active)) {
				refocusId = active.id;
			}
			return ok;
		})
	);

	// Closing or reloading the tab while edits wait or failed gets the browser's own question.
	beforeNavigate((nav) => {
		if (nav.willUnload && (editor?.unsaved || hasCommentDrafts())) nav.cancel();
	});

	/** ⤢ and «все»: the full card; the panel saves and closes first. A click with a modifier opens a tab. */
	async function openCard(e?: MouseEvent, warranty = false) {
		if (e && !plainClick(e)) return;
		e?.preventDefault();
		const id = order?.id;
		if (id === undefined) return;
		if (!(await orderPanel.close())) return;
		await goto(resolve(`orders/${id}${warranty ? '#warranty-cases' : ''}`));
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
		{ label: t.openCard, onselect: () => void openCard() },
		...(display.phone && order?.id === orderPanel.id ? orderActions.deleteMenuItems : [])
	]);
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
		statuses={orderActions.pickable}
		value={orderActions.statusValue}
		disabled={issued || !canEdit || !editor}
		onchange={(id, previous) => void orderActions.pickStatus(id, previous)}
	/>
{/snippet}

<SlideOver
	grouped
	bind:open={() => orderPanel.id !== null, (v) => !v && void orderPanel.close()}
	{title}
	onprev={orderPanel.hasNext(-1) ? () => orderPanel.next(-1) : undefined}
	onnext={orderPanel.hasNext(1) ? () => orderPanel.next(1) : undefined}
>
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
			<IconButton label={t.openCard} icon={Maximize2} onclick={() => void openCard()} />
		{/if}
	{/snippet}
	{#snippet header()}
		{#if orderPanel.back}
			<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved by whoever opened the panel -->
			<a class="back" href={orderPanel.back.href} onclick={goBack}>{orderPanel.back.label}</a>
		{/if}
		{#if order}
			<p class="meta num">
				{#if editor}<OrderDates {editor} {issued} />{/if}
				{#if pointName}<span aria-hidden="true">·</span><span>{pointName}</span>{/if}
				{#if editor}<span class="save-state"><SaveIndicator {editor} /></span>{/if}
			</p>
			{#if !display.phone}{@render statusPicker()}{/if}
			{#if orderActions.canAcceptWarranty && orderPanel.id === order.id}
				<Button size="sm" variant="primary" onclick={() => (orderActions.warrantyOpen = true)}
					>{t.warrantyCase}</Button
				>
			{/if}
		{/if}
	{/snippet}

	<div class="content" bind:this={body}>
		{#if editor}
			{@const ed = editor}
			{#key ed}
				{#if ed.order.deleted_at}<Callout tone="warning">{t.deletedReadOnly}</Callout>{/if}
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
					order={ed.order}
					autosave={ed.autosave}
					onresolve={settlementHandler(ed)}
					payments={orderPanel.id === ed.order.id ? payments : null}
					client={shownClient}
					{dictionaries}
					readonly={!canEdit}
					idPrefix="order-panel"
					partsTotal={parts?.total ?? 0}
					conflicts={ed.conflicts}
					flashed={ed.flashed}
					onkeep={(f) => ed.keep(f)}
					ontake={(f) => ed.take(f)}
					onflashend={(f) => ed.endFlash(f)}
					onopenclient={openClient}
					{warrantyCases}
					onwarranty={(e) => void openCard(e, true)}
				>
					{#snippet checklist()}
						{#if media}<ChecklistButton editor={ed} {media} readonly={!canEdit} />{/if}
						{#if canEdit && orderPanel.id === ed.order.id}
							<OrderDiagnostics orderId={ed.order.id} />
						{/if}
					{/snippet}
					{#snippet comments()}
						<OrderComments
							orderId={ed.order.id}
							canPost={canEdit && orderPanel.id === ed.order.id}
						/>
					{/snippet}
				</OrderFields>
				<Card padding="none">
					<div class="extras">
						{#if parts && !orderActions.reviewParts}
							<div>
								<OrderParts
									panel
									{parts}
									editor={ed}
									clientParts={dictionaries.client_part}
									pointId={ed.order.service_point_id}
									brand={ed.current.brand}
									model={ed.current.model}
								/>
							</div>
						{/if}
						{#if media}<div><OrderPhotos panel {media} readonly={!canEdit} /></div>{/if}
						<div>
							<OrderHistory
								orderId={ed.order.id}
								version={ed.order.version}
								refresh={(parts?.revision ?? 0) + (payments?.revision ?? 0)}
								onall={openCard}
							/>
						</div>
					</div>
				</Card>
			{/key}
		{:else if opened.notFound}
			<Callout tone="danger" title={ru.card.notFound(String(orderPanel.id))}>
				{ru.card.notFoundHint}
			</Callout>
		{:else if opened.loadError}
			<Callout tone="danger" title={t.loadFailed}>
				{opened.loadError}
				{#snippet actions()}
					<Button size="sm" onclick={() => void load(orderPanel.id)}>{ru.common.retry}</Button>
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
			{@render moreMenu('secondary')}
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
	.content {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.extras > div + div {
		border-top: 1px solid var(--border);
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
