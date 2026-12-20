<script lang="ts">
	import BookOpen from '@lucide/svelte/icons/book-open';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import Copy from '@lucide/svelte/icons/copy';
	import Link2 from '@lucide/svelte/icons/link-2';
	import Plus from '@lucide/svelte/icons/plus';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import type { StockCategory } from '$api/StockCategory';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import {
		canToggle,
		explicitlySkipped,
		selected,
		unresolved,
		type LoadTarget,
		type ReviewLine
	} from './decisions.js';
	import type { LoadReview } from './review.svelte.js';
	import LoadDetails from './LoadDetails.svelte';

	let {
		line,
		review,
		targets,
		categories,
		expanded,
		toggle,
		jumpTo,
		onshowdeleted
	}: {
		line: ReviewLine;
		review: LoadReview;
		targets: LoadTarget[];
		categories: StockCategory[];
		expanded: boolean;
		toggle: () => void;
		jumpTo: (row: number) => void;
		onshowdeleted?: (id: number) => void;
	} = $props();
	const t = ru.stock.load;
	const uid = $props.id();
	const number = $derived(line.row.source_row);
	const r = $derived(line.review);
	const sku = $derived(targets.includes('offer') ? line.row.sku : undefined);
	const bad = $derived(unresolved(line, review.input!.options));
	const currency = $derived(review.preview?.currency);
	const price = $derived(
		line.corrected || r.price === undefined
			? line.row.price || '—'
			: formatMoney(r.price, { currency })
	);
	const action = $derived.by(() => {
		if (line.corrected) return { label: t.needsReview, icon: RefreshCw, tone: 'info' };
		if (line.changed) return { label: 'Предложение изменилось', icon: CircleAlert, tone: 'error' };
		if (explicitlySkipped(line, review.input!.options))
			return { label: 'Пропуск', icon: BookOpen, tone: 'neutral' };
		const choice = line.choice;
		if (typeof choice?.stock === 'object')
			return { label: t.link(choice.stock.link.id), icon: Link2, tone: 'link' };
		if (choice?.stock === 'create' || choice?.stock === 'create_separate') {
			const alone = targets.includes('offer') && choice.offer === 'skip' && !r.offer;
			return {
				label: alone
					? 'Создать без связи'
					: choice.stock === 'create_separate'
						? 'Создать отдельно'
						: 'Создать позицию',
				icon: Plus,
				tone: 'create'
			};
		}
		if (typeof choice?.offer === 'object') {
			const onlyPrice = choice.offer.update.length === 1 && choice.offer.update[0] === 'price';
			const old = r.offer?.price;
			return {
				label: onlyPrice
					? 'Цена ' +
						(old === undefined ? '—' : formatMoney(old, { currency: null })) +
						' → ' +
						price
					: 'Обновить предложение',
				icon: RefreshCw,
				tone: 'info'
			};
		}
		if (choice?.offer === 'insert')
			return {
				label: targets.length === 2 ? 'Только в справочник' : t.catalog,
				icon: BookOpen,
				tone: 'neutral'
			};
		if (choice)
			return {
				label: choice.offer === 'auto' || choice.stock === 'auto' ? t.needsReview : 'Пропуск',
				icon: RefreshCw,
				tone: 'neutral'
			};
		if (bad)
			return {
				label:
					r.status === 'conflict'
						? 'Конфликт строк'
						: r.errors?.[0]?.field === 'price'
							? 'Проверьте цену'
							: 'Проверьте данные',
				icon: CircleAlert,
				tone: 'error'
			};
		if (r.duplicate_of)
			return { label: 'Повтор строки ' + r.duplicate_of, icon: Copy, tone: 'neutral' };
		const label = {
			skipped: 'Пропуск',
			empty: 'Пустая строка',
			unchanged: 'Без изменений',
			no_access: 'Нет прав',
			compare: 'Сверить',
			hidden: 'Предложение скрыто',
			linked: 'Уже связано',
			duplicate: 'Повтор',
			ready: 'Пропуск',
			conflict: 'Конфликт строк',
			invalid: 'Проверьте данные'
		}[r.status];
		return {
			label,
			icon: r.status === 'compare' ? CircleAlert : BookOpen,
			tone: r.status === 'compare' ? 'compare' : 'neutral'
		};
	});
</script>

{#snippet mark(target: LoadTarget)}
	{@const name = target === 'offer' ? t.catalog : t.stock}
	<div class="mark">
		{#if canToggle(line, target)}
			<Checkbox
				label={name + ', строка ' + number}
				bind:checked={() => selected(line, target), (value) => review.toggle(number, target, value)}
			/>
			{#if display.narrow}<span class="caption" aria-hidden="true"
					>{target === 'offer' ? ru.stock.catalog.open : t.stock}</span
				>{/if}
		{:else}
			<span class="stock-load-muted">{display.narrow ? name + ' ' : ''}—</span>
		{/if}
	</div>
{/snippet}
{#snippet expand()}
	<button
		class="open"
		type="button"
		aria-expanded={expanded}
		aria-controls={expanded ? uid : undefined}
		aria-label={'Строка ' + number + ', ' + line.row.name + ', ' + action.label}
		onclick={toggle}
	>
		<span class={'action ' + action.tone}
			><action.icon size={14} aria-hidden="true" /><span>{action.label}</span></span
		>
		<ChevronDown class="arrow" size={16} aria-hidden="true" />
	</button>
{/snippet}

<article
	data-source-row={number}
	class:bad
	class:duplicate={r.status === 'duplicate'}
	class:compact={display.narrow}
>
	{#if display.narrow}
		<div class="mobile">
			<div class="stock-load-line num">
				<span class="stock-load-muted">Строка {number}{sku ? ' · ' + sku : ''}</span>
				<strong class="price">{price}</strong>
			</div>
			<strong>{line.row.name || 'Без наименования'}</strong>
			<div class="stock-load-line">
				{#each targets as target (target)}{@render mark(target)}{/each}
			</div>
			{@render expand()}
		</div>
	{:else}
		<div class="stock-load-grid">
			<span class="num stock-load-muted">{number}</span>
			<div>
				<strong>{line.row.name || 'Без наименования'}</strong>
				{#if sku}<div class="stock-load-muted">{sku}</div>{/if}
			</div>
			<span class="price num">{price}</span>
			{#each targets as target (target)}{@render mark(target)}{/each}
			{@render expand()}
		</div>
	{/if}
	{#if expanded}
		<div id={uid} class="details">
			<LoadDetails {line} {review} {categories} {onshowdeleted} {jumpTo} />
		</div>
	{/if}
</article>

<style>
	article {
		border-top: 1px solid var(--border);
	}
	.price {
		text-align: right;
	}
	.bad {
		background: var(--danger-soft);
	}
	.bad .price {
		color: var(--danger-text);
	}
	.duplicate {
		background: var(--surface-2);
		color: var(--text-2);
	}
	.open,
	.action,
	.mark {
		display: flex;
		gap: var(--space-1);
		align-items: center;
	}
	.mark {
		position: relative;
		justify-content: center;
	}
	.mark :global(.row) {
		justify-content: center;
		min-width: var(--control-lg);
	}
	.mark :global(.row .text) {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	.mobile {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-2);
	}
	.mobile .mark {
		justify-content: flex-start;
		gap: var(--space-2);
	}
	.mobile .mark :global(.row) {
		position: absolute;
		inset: 0;
		justify-content: flex-start;
	}
	.caption {
		display: flex;
		align-items: center;
		min-height: var(--touch-target);
		padding-left: var(--space-6);
		pointer-events: none;
		font-size: var(--text-sm);
		font-weight: 500;
	}
	.open {
		width: 100%;
		min-height: var(--control-md);
		justify-content: space-between;
		cursor: pointer;
		font: inherit;
		color: var(--text-2);
		text-align: left;
		background: none;
		border: 0;
		padding: 0;
		border-radius: var(--radius-sm);
	}
	.open:hover {
		color: var(--accent-text);
	}
	.mobile .open {
		min-height: var(--touch-target);
	}
	.action {
		font-size: var(--text-sm);
		font-weight: 500;
		padding: var(--space-1) var(--space-2);
		border-radius: var(--radius-sm);
		text-align: left;
	}
	.open :global(svg) {
		flex: none;
	}
	.open[aria-expanded='true'] :global(.arrow) {
		transform: rotate(180deg);
	}
	.create {
		color: var(--success-text);
		background: var(--success-soft);
	}
	.error {
		color: var(--danger-text);
	}
	.compare {
		color: var(--warning-text);
		background: var(--warning-soft);
	}
	.link {
		color: var(--accent-text);
		background: var(--accent-soft);
	}
	.info {
		color: var(--info-text);
		background: var(--info-soft);
	}
	.neutral {
		background: var(--surface-3);
	}
	.details {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		padding: var(--space-3);
		background: var(--surface-2);
	}
</style>
