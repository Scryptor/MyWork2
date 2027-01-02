<script lang="ts">
	import { latestCommentId } from '#lib/orders/comment-drafts.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import CalendarClock from '@lucide/svelte/icons/calendar-clock';
	import FolderOpen from '@lucide/svelte/icons/folder-open';
	import History from '@lucide/svelte/icons/history';
	import { orderPanel } from './panel.svelte.js';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { tick, untrack } from 'svelte';
	import { resolve } from '$app/paths';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import type { OrderActions } from '#lib/orders/actions.svelte.js';
	import { createCardHistory } from '#lib/orders/card-history.svelte.js';
	import type { OrderEditor } from '#lib/orders/editor.svelte.js';
	import { plainClick } from '#lib/app/plain-click.js';
	import type { createOpenOrder } from '#lib/orders/open-order.svelte.js';
	import { createWarrantyCases } from '#lib/orders/warranty-cases.svelte.js';
	import { historyItems, statusTimeline } from '#lib/orders/history.js';
	import OrderComments from '#lib/orders/OrderComments.svelte';
	import OrderFields from '#lib/orders/OrderFields.svelte';
	import OrderStatusTimeline from '#lib/orders/OrderStatusTimeline.svelte';
	import OrderFiles from '#lib/orders/OrderFiles.svelte';
	import { settlementHandler } from '#lib/orders/payments.svelte.js';
	import OrderParts from '#lib/orders/OrderParts.svelte';
	import OrderPhotos from '#lib/orders/OrderPhotos.svelte';
	import ChecklistButton from '#lib/checklists/ChecklistButton.svelte';
	import OrderDiagnostics from '#lib/diagnostics/OrderDiagnostics.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Section from '#lib/ui/Section.svelte';
	import TabPane from '#lib/ui/TabPane.svelte';
	import Timeline from '#lib/ui/Timeline.svelte';
	import type { Snippet } from 'svelte';
	import type { OrderDictionaries } from './order-dictionaries.svelte.js';

	let {
		editor,
		opened,
		id,
		dictionaries,
		orderActions,
		columns = 0,
		onopenclient,
		warrantyTarget = $bindable(null),
		tab = $bindable('order'),
		beforeFields
	}: {
		editor: OrderEditor;
		opened: ReturnType<typeof createOpenOrder>;
		id: number | null;
		dictionaries: OrderDictionaries;
		orderActions: OrderActions;
		columns?: 0 | 1 | 2 | 3;
		onopenclient?: (e: MouseEvent) => void;
		warrantyTarget?: number | null;
		tab?: string;
		beforeFields?: Snippet;
	} = $props();
	const t = ru.order;
	const c = ru.card;
	const embedded = $derived(columns > 0);
	const bare = $derived(embedded || display.cardColumns);
	const order = $derived(editor.order);
	const shownClient = $derived(opened.client);
	const media = $derived(opened.media);
	const parts = $derived(opened.parts);
	const payments = $derived(opened.payments);
	const canEdit = $derived(orderActions.canEdit);
	const canEditDates = $derived(canEdit && app.can('order_dates_edit'));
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
	const timeline = $derived(order ? statusTimeline(journal.timeline, order, app.statuses) : []);
	const padding = $derived(embedded || display.phone ? 'sm' : 'md');
	const warrantyCases = createWarrantyCases(() => (order?.id === id ? order : null));

	let orderFields = $state<ReturnType<typeof OrderFields> | null>(null);
	let partSection = $state<ReturnType<typeof OrderParts> | null>(null);
	let commentsSection = $state<ReturnType<typeof OrderComments> | null>(null);

	export function showSection(section: 'parts' | 'comment' | 'prepay' | 'pay') {
		if (section === 'parts') partSection?.addPart();
		else if (section === 'comment') commentsSection?.focusComment();
		else orderFields?.openPayment(section === 'prepay');
	}

	export function commitDeviceNotes() {
		orderFields?.commitDeviceNotes();
	}
	let warrantySection = $state<HTMLElement | null>(null);

	// На узком экране сначала открываем вкладку. Прямая ссылка может прийти до загрузки заказа.
	function openWarranty(e: MouseEvent) {
		if (!plainClick(e)) return;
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
</script>

{#snippet partsCard(ed: OrderEditor)}
	{#if parts && !orderActions.reviewParts}
		<Card {padding}>
			<OrderParts
				bind:this={partSection}
				panel={embedded && columns === 1}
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
			<div class="review" data-order-section={ru.orderParts.title}>
				<OrderParts
					bind:this={partSection}
					{parts}
					editor={ed}
					clientParts={dictionaries.client_part}
					pointId={ed.order.service_point_id}
					brand={ed.current.brand}
					model={ed.current.model}
					onreviewed={() => orderActions.finishReview()}
				/>
			</div>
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
			idPrefix={embedded ? 'order-panel' : 'order-card'}
			{onopenclient}
			{columns}
			extraWarranty={embedded ? warranty : undefined}
			extraPhotos={embedded ? photosCard : undefined}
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
				{#if canEdit && id === ed.order.id}
					<OrderDiagnostics orderId={ed.order.id} />
				{/if}
			{/snippet}
			{#snippet comments()}
				<OrderComments
					bind:this={commentsSection}
					orderId={ed.order.id}
					canPost={canEdit && id === ed.order.id}
				/>
			{/snippet}
		</OrderFields>
		{#if !bare}{@render partsCard(ed)}{/if}
	{/key}
{/snippet}

{#snippet cut()}
	{#if journal.timelineCut !== null}
		<p class="muted">{c.timelineCut(countLabel(journal.timelineCut, c.entryForms))}</p>
	{/if}
{/snippet}

{#snippet side(ed: OrderEditor)}
	<div class="side">
		<TabPane value="history" {bare}>
			<div class="group">
				<div class="statuses" data-order-section={c.statuses}>
					<Card {padding}>
						<Section
							title={c.statuses}
							icon={CalendarClock}
							help={ru.help.order.statuses(app.statusVisibilitySupported)}
							region
						>
							{#if journal.failed}
								<p class="muted">{t.historyFailed}</p>
								<Button size="sm" aria-label={c.retryStatuses} onclick={retryTimeline}
									>{ru.common.retry}</Button
								>
							{:else}
								{#key ed}
									<OrderStatusTimeline
										editor={ed}
										{journal}
										editable={canEditDates}
										visibilitySupported={app.statusVisibilitySupported}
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
				{#if !embedded}{@render warranty()}{/if}
				<div class="journal" data-order-section={c.changes}>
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
		<TabPane value="files" {bare}>
			<div class="group">
				{#if parts && !orderActions.reviewParts && bare}
					<div class="parts" data-order-section={ru.orderParts.title}>{@render partsCard(ed)}</div>
				{/if}
				{#if media}
					{#if !embedded}{@render photosCard()}{/if}
					<div class="files" data-order-section={c.files}>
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

{#snippet warranty()}
	<div
		class="warranty"
		data-order-section={c.warrantyCases}
		id={embedded ? 'panel-warranty-cases' : 'warranty-cases'}
		tabindex="-1"
		bind:this={warrantySection}
	>
		<Card {padding}>
			<Section title={c.warrantyCases} icon={ShieldCheck} help={ru.help.order.warrantyCases} region>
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
										<a
											href={resolve(`orders/${w.order_id}`)}
											onclick={(event) => {
												if (embedded && w.order_id && plainClick(event)) {
													event.preventDefault();
													void orderPanel.open(w.order_id);
												}
											}}>№ {w.order_id}</a
										>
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
{/snippet}
{#snippet photosCard()}
	{#if media}
		<div class="photos" data-order-section={c.photos}>
			<Card {padding}
				><OrderPhotos
					panel={columns === 1}
					card={columns !== 1}
					{media}
					readonly={!canEdit}
				/></Card
			>
		</div>
	{/if}
{/snippet}
<div
	class="layout"
	class:embedded
	class:columns={!embedded && bare}
	class:two={columns === 2}
	class:three={columns === 3}
>
	<TabPane value="order" {bare}>
		<div class="fields">
			{@render beforeFields?.()}
			{@render fields(editor)}
		</div>
	</TabPane>
	<div
		class="aside"
		role={bare ? 'complementary' : undefined}
		aria-label={bare ? c.history : undefined}
	>
		{@render side(editor)}
	</div>
</div>

<style>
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

	.embedded {
		--gutter: var(--space-3);
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--gutter);
		align-items: start;
	}
	.review {
		grid-column: 1/-1;
	}
	.embedded .fields {
		display: contents;
	}
	.three {
		grid-template-columns: minmax(0, 1.1fr) repeat(2, minmax(0, 1fr));
	}
	.two .side {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		align-items: start;
	}
	.embedded:not(.two) .group {
		display: contents;
	}
	.embedded .journal-scroll {
		max-height: 14rem;
	}
	.embedded .warranty,
	.embedded .photos {
		order: initial;
		min-width: 0;
	}
</style>
