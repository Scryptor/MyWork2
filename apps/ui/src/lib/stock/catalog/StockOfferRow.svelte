<script lang="ts">
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Eye from '@lucide/svelte/icons/eye';
	import EyeOff from '@lucide/svelte/icons/eye-off';
	import Link2 from '@lucide/svelte/icons/link-2';
	import Pencil from '@lucide/svelte/icons/pencil';
	import Plus from '@lucide/svelte/icons/plus';
	import Unlink from '@lucide/svelte/icons/unlink';
	import type { StockOffer } from '$api/StockOffer';
	import { app } from '#lib/app/context.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import { offerPrice, supplierCode } from './offer-text.js';
	import type { OfferAction } from './StockOfferAction.svelte';
	import './catalog.css';

	let {
		offer,
		onadd,
		onopenitem,
		onshowdeleted,
		onedit,
		onaction,
		onlink
	}: {
		offer: StockOffer;
		onadd: (row: StockOffer) => void;
		onopenitem: (id: number) => void;
		onshowdeleted?: (id: number) => void;
		onedit: (row: StockOffer) => void;
		onaction: (command: OfferAction) => void;
		onlink: (row: StockOffer) => void;
	} = $props();
	const t = ru.stock.catalog;
	const link = $derived(offer.link);
	const canEdit = $derived(app.can('stock_edit'));
	const canCreate = $derived(app.can('stock_create'));
	const deleted = $derived(link.kind === 'deleted' && app.can('stock_delete'));
	const label = $derived('Действия · ' + offer.name);
	const menu = $derived.by(() => {
		const row = offer;
		const items: MenuItem[] = [{ label: 'Изменить', icon: Pencil, onselect: () => onedit(row) }];
		if (link.kind === 'live' || deleted)
			items.push({
				label: t.unlink,
				icon: Unlink,
				onselect: () => onaction({ kind: 'unlink', offer: row })
			});
		items.push(
			row.hidden
				? { label: 'Вернуть', icon: Eye, onselect: () => onaction({ kind: 'restore', offer: row }) }
				: { label: 'Скрыть', icon: EyeOff, onselect: () => onaction({ kind: 'hide', offer: row }) }
		);
		return items;
	});
</script>

<article class="stock-offer-row" aria-label={offer.name}>
	<strong class="stock-offer-line">
		<span>{offer.name}</span>
		<span class="num">{offerPrice(offer.price)}</span>
	</strong>
	<div class="stock-offer-muted">
		{supplierCode(offer)} · {formatDate(offer.updated_at)}
		{#if offer.hidden}<Badge tone="warning">{t.hidden}</Badge>{/if}
	</div>
	<div class="stock-offer-actions">
		{#if link.kind === 'live'}
			{@const id = link.id}
			<Button size="sm" icon={Link2} title={link.display_name} onclick={() => onopenitem(id)}
				>{t.openItem(id)}</Button
			>
		{:else if link.kind === 'deleted' && deleted}
			{@const id = link.id}
			<Button size="sm" onclick={() => onshowdeleted?.(id)}>{t.deleted(id)}</Button>
		{:else if link.kind !== 'free'}
			<span class="stock-offer-muted">{t.unavailable}</span>
		{:else if !offer.hidden}
			{#if canCreate}<Button size="sm" icon={Plus} onclick={() => onadd(offer)}
					>{ru.stock.add}</Button
				>{/if}
			{#if canEdit}<Button
					size="sm"
					variant={canCreate ? 'ghost' : 'secondary'}
					onclick={() => onlink(offer)}>{t.linkItem}</Button
				>{/if}
			{#if !canEdit && !canCreate}<span class="stock-offer-muted">Без связи</span>{/if}
		{/if}
		{#if canEdit}
			<div class="more">
				<DropdownMenu items={menu} {label}>
					{#snippet trigger(props)}
						<IconButton {...props} {label} icon={Ellipsis} size="sm" />
					{/snippet}
				</DropdownMenu>
			</div>
		{/if}
	</div>
</article>

<style>
	.more {
		margin-inline-start: auto;
	}
	.stock-offer-actions {
		margin-top: var(--space-1);
	}
</style>
