<script lang="ts">
	import type { CashBook } from '$api/CashBook';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import { formatMoney } from '#lib/format/money.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { methodClosing, methods, operationColumns } from './view.js';
	let {
		book,
		legacyAmount,
		onreview,
		expanded,
		ontoggle,
		openingButton = $bindable(),
		onmethod,
		onopening
	}: {
		book: CashBook;
		legacyAmount: number | null;
		onreview: () => void;
		expanded: boolean;
		ontoggle?: () => void;
		openingButton?: HTMLButtonElement;
		onmethod: (m: string) => void;
		onopening?: () => void;
	} = $props();
	const columns = [['opening', 'На начало'], ...operationColumns, ['closing', 'На конец']] as const;
	const visible = $derived(
		Object.entries(methods).filter(
			([key]) => key === 'cash' || book.by_method.some((r) => r.key === key)
		)
	);
</script>

<section
	class="overview"
	aria-label="Остатки за период"
	class:narrow={display.narrow}
	class:phone={display.phone}
>
	<dl>
		{#each columns as [key, title] (key)}
			{@const value = book.totals[key]}
			{@const disclosure = key === 'opening' && ontoggle}
			<div
				class:final={key === 'closing'}
				class:disclosure={!!disclosure}
				class:expanded={disclosure && expanded}
			>
				<dt>
					{#if disclosure}
						<button
							type="button"
							bind:this={openingButton}
							aria-label={`${title} · ${formatMoney(value)}`}
							aria-expanded={expanded}
							aria-controls={expanded ? 'cash-opening' : undefined}
							onclick={disclosure}>{title}</button
						>
					{:else}
						{title}
					{/if}
				</dt>
				<dd
					class="num"
					class:positive={key === 'income' && value > 0}
					class:negative={value < 0 || (key === 'expense' && value > 0)}
				>
					{formatMoney(value)}
					{#if disclosure}
						{@const Chevron = expanded ? ChevronUp : ChevronDown}
						<Chevron size={16} aria-hidden="true" />
					{/if}
				</dd>
			</div>
		{/each}
	</dl>
	<div class="detail">
		{#each visible as [key, label] (key)}
			{@const value = methodClosing(book.by_method, key)}
			<button
				type="button"
				class:cash={key === 'cash'}
				onclick={() => onmethod(key)}
				title={`Показать операции · ${label}`}
				>{label}
				<strong class="num" class:negative={value < 0}>{formatMoney(value)}</strong></button
			>
		{/each}
		{#if onopening}
			<span class="opening"
				><Button size="sm" variant="ghost" onclick={onopening}>Начальный остаток</Button></span
			>
		{/if}
	</div>
	{#if legacyAmount !== null}
		<Callout tone="warning">
			<div class="legacy">
				<div>
					<strong
						>Предоплаты из MyWork 2{#if Number.isSafeInteger(legacyAmount)}
							· {formatMoney(legacyAmount)}{/if}</strong
					>
					<div>
						Сверьте старые авансы с остатком «Не указан». Точка оплаты определена по заказу.
					</div>
				</div>
				<Button size="sm" onclick={onreview}>Проверить остаток</Button>
			</div>
		</Callout>
	{:else if book.estimated}
		<p>
			У старых платежей точка определена по заказу. Проверьте начальные остатки, если история
			неполная.
		</p>
	{/if}
</section>

<style>
	.legacy {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		overflow-wrap: anywhere;
	}
	.overview {
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
		overflow: hidden;
	}
	dl {
		display: grid;
		margin: 0;
		grid-template-columns: repeat(5, minmax(0, 1fr)) minmax(0, 1.15fr);
	}
	dl > div {
		padding: var(--space-3);
		min-width: 0;
	}
	dt {
		color: var(--text-2);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
	dd {
		margin: var(--space-1) 0 0;
		font-size: var(--text-xl);
		font-weight: 600;
		line-height: var(--leading-tight);
		overflow-wrap: anywhere;
	}
	.final {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.final dt {
		color: var(--accent-text);
	}
	.positive {
		color: var(--success-text);
	}
	.detail {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		border-top: 1px solid var(--border);
		padding: var(--space-2) var(--space-3);
	}
	.disclosure {
		position: relative;
		color: var(--accent-text);
	}
	.disclosure button {
		padding: 0;
		background: none;
		border: none;
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	.disclosure button::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.disclosure:hover,
	.disclosure:focus-within {
		background: var(--accent-soft);
	}
	.expanded {
		box-shadow: inset 0 -2px var(--accent);
	}
	.disclosure dd :global(svg) {
		vertical-align: middle;
	}
	.detail button {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-1-5);
		min-height: var(--control-sm);
		border: none;
		background: none;
		cursor: pointer;
		font: inherit;
		color: var(--text-2);
		padding: var(--space-1) 0;
	}
	.detail button:hover {
		color: var(--accent-text);
		text-decoration: underline;
	}
	strong {
		color: var(--text);
		font-weight: 600;
	}
	.cash strong {
		font-size: var(--text-lg);
	}
	.negative {
		color: var(--danger-text);
	}
	.opening {
		margin-inline-start: auto;
	}
	p {
		margin: 0;
		padding: var(--space-2) var(--space-3);
		background: var(--warning-soft);
		color: var(--warning-text);
		font-size: var(--text-sm);
	}
	.narrow dl,
	:global([data-width='md']) dl {
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
	.phone dl {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.phone dl > div {
		padding: var(--space-2) var(--space-3);
	}
	.phone dd {
		font-size: var(--text-lg);
	}
	.phone .opening {
		margin-inline-start: 0;
	}
</style>
