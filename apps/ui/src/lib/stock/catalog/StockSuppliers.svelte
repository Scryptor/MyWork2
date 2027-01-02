<script lang="ts">
	import Info from '@lucide/svelte/icons/info';
	import Link2 from '@lucide/svelte/icons/link-2';
	import Truck from '@lucide/svelte/icons/truck';
	import { onDestroy, untrack } from 'svelte';
	import type { StockItem } from '$api/StockItem';
	import type { StockOffer } from '$api/StockOffer';
	import { app } from '#lib/app/context.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import type { StockEditor } from '../editor.svelte.js';
	import { catalogList, offersPage } from './catalog-list.svelte.js';
	import { offerPrice, supplierCode } from './offer-text.js';
	import StockLinkPicker from './StockLinkPicker.svelte';
	import StockOfferAction, { type OfferAction } from './StockOfferAction.svelte';
	import './catalog.css';

	let {
		editor,
		saved,
		oncatalog,
		onchanged
	}: {
		editor: StockEditor;
		saved: (ed: StockEditor) => Promise<boolean>;
		oncatalog?: () => void;
		onchanged?: () => void;
	} = $props();

	const t = ru.stock.catalog;
	const id = $derived(editor.item.id);
	const canEdit = $derived(app.can('stock_edit'));
	const results = catalogList(() => ({ query: '', stock_item_id: id }), offersPage);
	const list = $derived(results.list);
	// Смена связей отражается в журнале без обновления версии карточки.
	// Новая страница и смена сортировки не означают появления связи.
	let previous: { id: number; total: number; ids: number[] } | undefined;
	$effect(() => {
		if (list.loading || list.error) return;
		const next = {
			id,
			total: list.total,
			ids: list.rows.map((row) => row.id).sort((a, b) => a - b)
		};
		if (
			previous?.id === id &&
			(previous.total !== next.total ||
				(previous.ids.length === next.ids.length &&
					previous.ids.some((value, i) => value !== next.ids[i])))
		) {
			untrack(() => onchanged?.());
		}
		previous = next;
	});
	let expanded = $state(false);
	let choosing = $state.raw<StockItem | null>(null);
	let command = $state.raw<OfferAction | null>(null);
	let preparing = $state(false);
	let active = true;
	onDestroy(() => (active = false));

	async function prepare(offer?: StockOffer) {
		if (preparing || !canEdit) return;
		const ed = editor;
		preparing = true;
		try {
			if (!(await saved(ed)) || !active || ed !== editor || !canEdit) return;
			if (offer) command = { kind: 'unlink', offer, item: ed.item };
			else choosing = ed.item;
		} finally {
			preparing = false;
		}
	}

	export function refresh() {
		results.refresh();
	}

	export function expand() {
		expanded = true;
	}

	function changed() {
		command = null;
		choosing = null;
		refresh();
	}
</script>

<Card padding="none">
	<Disclosure
		title={t.suppliers}
		icon={Truck}
		meta={list.error ? '' : results.loading && !list.rows.length ? '…' : String(list.total)}
		bind:expanded
	>
		{#if expanded}
			<div>
				{#each list.rows as offer (offer.id)}
					<article class="stock-offer-row" aria-label={offer.name}>
						<strong class="stock-offer-line">
							<span>{supplierCode(offer)}</span>
							<span class="num">{offerPrice(offer.price)}</span>
						</strong>
						<div class="stock-offer-muted">
							{offer.name}
							{#if offer.hidden}<Badge tone="warning">{t.hidden}</Badge>{/if}
						</div>
						<div class="stock-offer-line">
							<span class="stock-offer-muted">Обновлено {formatDate(offer.updated_at)}</span>
							{#if canEdit}
								<div class="stock-offer-actions">
									<Button
										variant="ghost"
										size="sm"
										disabled={preparing}
										onclick={() => prepare(offer)}>{t.unlink}</Button
									>
								</div>
							{/if}
						</div>
					</article>
				{:else}
					{#if !list.error}<div class="stock-offer-muted" role="status">
							{results.loading ? ru.common.loading : t.empty}
						</div>{/if}
				{/each}
				{#if list.error}
					<div role="alert">{list.error.message}</div>
					<Button size="sm" onclick={results.retry}>{ru.common.retry}</Button>
				{:else if list.total > list.rows.length}
					<Button size="sm" busy={list.loading} onclick={list.loadMore}>{t.more}</Button>
				{/if}
			</div>
			<div class="stock-offer-actions actions">
				{#if canEdit}<Button icon={Link2} size="sm" disabled={preparing} onclick={() => prepare()}
						>{t.linkOffer}</Button
					>{/if}
				{#if oncatalog}<Button size="sm" variant="ghost" onclick={oncatalog}>В справочник</Button
					>{/if}
			</div>
		{/if}
	</Disclosure>
</Card>

{#if expanded}
	<div class="stock-offer-issue stock-offer-muted hint">
		<Info size={16} aria-hidden="true" />
		<span
			>Цены поставщиков для сравнения. В себестоимость заказа входит цена из карточки — {formatMoney(
				editor.item.price
			)}.</span
		>
	</div>
{/if}

{#if choosing && choosing.id === id && canEdit}
	<StockLinkPicker
		source={choosing}
		onclose={() => (choosing = null)}
		onpick={(offer, item) => (command = { kind: 'link', offer, item })}
	/>
{/if}
{#if command && command.item?.id === id && canEdit}
	<StockOfferAction
		{command}
		{editor}
		onclose={() => (command = null)}
		onsaved={changed}
		onrefresh={refresh}
	/>
{/if}

<style>
	.actions {
		justify-content: space-between;
	}
	.hint {
		padding: var(--space-1) var(--space-2);
	}
	.stock-offer-row:first-child {
		border: 0;
		padding-top: 0;
	}
	.stock-offer-row:last-child {
		padding-bottom: 0;
	}
</style>
