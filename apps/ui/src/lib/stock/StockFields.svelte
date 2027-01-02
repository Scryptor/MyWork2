<!-- The fields of a position (decision 18): text is saved a moment after the last key or on leaving the
     field, choices at once. A conflict marks the disputed fields with «Оставить моё» / «Взять новое». -->
<script lang="ts">
	import Link2 from '@lucide/svelte/icons/link-2';
	import NotebookPen from '@lucide/svelte/icons/notebook-pen';
	import Package from '@lucide/svelte/icons/package';
	import Tags from '@lucide/svelte/icons/tags';
	import type { Snippet } from 'svelte';
	import type { StockCategory } from '$api/StockCategory';
	import type { StockItem } from '$api/StockItem';
	import type { StockOriginalText } from '$api/StockOriginalText';
	import { stockOriginalText } from '#lib/api/stock.js';
	import { formatMoney } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import type { Autosave } from '#lib/orders/autosave.js';
	import Callout from '#lib/ui/Callout.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import FieldDispute from '#lib/ui/FieldDispute.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import type { StockConflict, StockEditField, StockValues } from './editor.svelte.js';
	import {
		generatedStockName,
		MAX_STOCK_QUANTITY,
		STOCK_FIELDS,
		MAX_TEXT_CHARS,
		MAX_NOTE_CHARS
	} from './fields.js';
	import { categoryPath } from './categories.js';
	import StockCompatibility from './StockCompatibility.svelte';
	import { deviceList } from './compatibility.js';
	import StockCategoryPicker from './StockCategoryPicker.svelte';

	let {
		item,
		autosave,
		categories = [],
		dictionaries,
		readonly = false,
		categoryMap,
		suppliers,
		errors = {},
		conflicts = new Map(),
		flashed = new Set(),
		onkeep,
		ontake,
		onflashend
	}: {
		item: StockItem;
		autosave: Autosave<StockValues>;
		categories?: StockCategory[];
		/** The dictionaries behind the choices: by the field they fill. */
		dictionaries: Record<'part_type' | 'device_type' | 'brand' | 'color', string[]>;
		/** No editing (no right to edit the stock). */
		readonly?: boolean;
		categoryMap?: Snippet;
		suppliers?: Snippet;
		/** What the server said is wrong with a field. */
		errors?: Partial<Record<string, string>>;
		conflicts?: ReadonlyMap<StockEditField, StockConflict>;
		flashed?: ReadonlySet<StockEditField>;
		onkeep?: (field: StockEditField) => void;
		ontake?: (field: StockEditField) => void;
		onflashend?: (field: StockEditField) => void;
	} = $props();

	const t = ru.stock;
	let compatibilityEditor = $state<StockCompatibility>();
	export function hasPending() {
		return compatibilityEditor?.hasPending() ?? false;
	}
	export function commitPending() {
		return compatibilityEditor?.commitPending() ?? true;
	}
	const o = ru.order;
	/** What the field shows: own unsaved value, or the position's. */
	const shown = <K extends StockEditField>(f: K): StockValues[K] => autosave.value(f, item[f]);
	const choices = (f: keyof typeof dictionaries) => dictionaries[f].map((value) => ({ value }));

	const itemId = $derived(item.id);
	let original = $state.raw<StockOriginalText | null>(null);
	let originalFailed = $state(false);
	$effect(() => {
		let active = true;
		original = null;
		originalFailed = false;
		stockOriginalText(itemId).then(
			(data) => {
				if (active) original = data;
			},
			() => {
				if (active) originalFailed = true;
			}
		);
		return () => {
			active = false;
		};
	});

	// HTML maxlength counts UTF-16 code units. For an imported excess the server
	// compares Unicode characters with the last saved value, including intermediate edits.
	const lengthOf = (text: string) => Array.from(text.trim()).length;
	const limits = { name: MAX_TEXT_CHARS, note: MAX_NOTE_CHARS };
	const extended = (field: 'name' | 'note') => lengthOf(item[field]) > limits[field];
	const hint = (field: 'name' | 'note') => {
		const limit = limits[field];
		const length = lengthOf(shown(field));
		return length > limit ? t.longText(length, limit) : undefined;
	};
	const textError = (field: 'name' | 'note') => {
		const max = Math.max(limits[field], lengthOf(item[field]));
		return lengthOf(shown(field)) > max
			? t.errors.tooLong(STOCK_FIELDS[field], max)
			: errors[field];
	};

	/** The name the server makes when the field stays empty: the hint of the field. */
	const generatedName = $derived(
		generatedStockName({
			part_type: shown('part_type'),
			device_type: shown('device_type'),
			brand: shown('brand'),
			model: shown('model'),
			color: shown('color')
		})
	);

	/** A price typed that is not an amount is not sent. */
	let priceInvalid = $state(false);

	/** Leaving a field saves what was typed in it; another window taking focus (Alt-Tab) is not leaving. */
	function leave(e: FocusEvent) {
		void autosave.flush().catch(() => {});
		if (e.relatedTarget === null || !document.hasFocus()) return;
		autosave.release();
	}

	function asText(f: StockEditField, v: unknown): string {
		if (f === 'compatibility') return deviceList(v as StockItem['compatibility']) || o.empty;
		if (f === 'category_id') return categoryPath(categories, v as number | null);
		if (v === null || v === '') return o.empty;
		return f === 'price' ? formatMoney(v as number) : String(v);
	}
</script>

{#snippet source(field: 'name' | 'note')}
	{#if original?.[field]}
		<details>
			<summary>{field === 'name' ? t.originalName : t.originalNote}</summary>
			<p>{original[field]}</p>
		</details>
	{/if}
{/snippet}

{#snippet dispute(f: StockEditField)}
	{@const c = conflicts.get(f)}
	{#if c}
		<FieldDispute
			label={STOCK_FIELDS[f]}
			theirs={asText(f, c.theirs)}
			onkeep={() => onkeep?.(f)}
			ontake={() => ontake?.(f)}
		/>
	{/if}
{/snippet}

{#snippet flashable(f: StockEditField, body: Snippet)}
	<div class="flashable" class:flash={flashed.has(f)} onanimationend={() => onflashend?.(f)}>
		{@render body()}
		{@render dispute(f)}
	</div>
{/snippet}

<!-- Disputed fields are only decided by the buttons: typing would settle them. -->
{#snippet text(f: 'name' | 'model')}
	{#snippet body()}
		<TextInput
			id="stock-{f}"
			label={STOCK_FIELDS[f]}
			help={f === 'name' ? ru.help.stock.name : undefined}
			placeholder={f === 'name' ? generatedName : undefined}
			autocomplete="off"
			maxlength={f === 'name' && extended('name') ? undefined : MAX_TEXT_CHARS}
			hint={f === 'name'
				? (hint('name') ?? (!shown('name').trim() && generatedName ? generatedName : undefined))
				: undefined}
			disabled={readonly || conflicts.has(f)}
			error={f === 'name' ? textError('name') : errors[f]}
			bind:value={() => shown(f), (v) => autosave.edit(f, v)}
		/>
		{#if f === 'name'}{@render source('name')}{/if}
	{/snippet}
	{@render flashable(f, body)}
{/snippet}

{#snippet choice(f: keyof typeof dictionaries)}
	{#snippet body()}
		<Combobox
			id="stock-{f}"
			label={STOCK_FIELDS[f]}
			items={choices(f)}
			disabled={readonly || conflicts.has(f)}
			error={errors[f]}
			bind:value={() => shown(f), (v) => autosave.edit(f, v)}
			onselect={(v) => autosave.commit(f, v)}
		/>
	{/snippet}
	{@render flashable(f, body)}
{/snippet}

{#snippet count(f: 'quantity' | 'restock_threshold')}
	{#snippet body()}
		<QuantityInput
			id="stock-{f}"
			max={MAX_STOCK_QUANTITY}
			label={STOCK_FIELDS[f]}
			help={f === 'restock_threshold' ? ru.help.stock.threshold : undefined}
			disabled={readonly || conflicts.has(f)}
			error={errors[f]}
			value={shown(f)}
			onchange={(v) => autosave.edit(f, v)}
		/>
	{/snippet}
	{@render flashable(f, body)}
{/snippet}

{#snippet price()}
	<MoneyInput
		id="stock-price"
		label={STOCK_FIELDS.price}
		help={ru.help.stock.price}
		nullable={false}
		disabled={readonly || conflicts.has('price')}
		error={errors.price}
		bind:invalid={priceInvalid}
		bind:value={
			() => shown('price') as number | null,
			(v) => {
				if (!priceInvalid && v !== null) autosave.edit('price', v);
			}
		}
	/>
{/snippet}

{#snippet category()}
	<StockCategoryPicker
		id="stock-category_id"
		{categories}
		readonly={readonly || conflicts.has('category_id')}
		error={errors.category_id}
		bind:value={() => shown('category_id'), (v) => autosave.commit('category_id', v)}
	/>
{/snippet}

{#snippet compatibility()}
	<StockCompatibility
		bind:this={compatibilityEditor}
		panel
		brand={shown('brand')}
		model={shown('model')}
		brands={dictionaries.brand}
		value={shown('compatibility') ?? []}
		readonly={readonly || !item.compatibility || conflicts.has('compatibility')}
		error={errors.compatibility}
		onchange={(v) => autosave.commit('compatibility', v)}
	/>
	{#if !item.compatibility && !readonly}
		<small>{t.compatibility.updateServer}</small>
	{/if}
{/snippet}

{#snippet note()}
	<Textarea
		id="stock-note"
		minRows={2}
		maxlength={extended('note') ? undefined : MAX_NOTE_CHARS}
		hint={hint('note')}
		disabled={readonly || conflicts.has('note')}
		error={textError('note')}
		bind:value={() => shown('note'), (v) => autosave.edit('note', v)}
	/>
	{@render source('note')}
{/snippet}

<div class="fields" onfocusout={leave}>
	{#if conflicts.size > 0}
		<Callout tone="warning" title={t.conflictTitle}>{o.conflictText}</Callout>
	{/if}

	{#if originalFailed && (extended('name') || extended('note'))}
		<Callout tone="warning">{t.originalFailed}</Callout>
	{/if}
	<Card padding="sm">
		<Section title="Цена и закупка" icon={Tags} region>
			<div class="grid">
				{#if !item.balances}{@render count('quantity')}{/if}
				{@render flashable('price', price)}
				{@render count('restock_threshold')}
			</div>
		</Section>
	</Card>
	{@render suppliers?.()}
	<Card padding="sm">
		<Section title="Запчасть" icon={Package} region>
			{@render text('name')}
			{@render flashable('category_id', category)}
			{@render categoryMap?.()}
			<div class="grid">
				{@render choice('part_type')}
				{@render choice('device_type')}
				{@render choice('brand')}
				{@render text('model')}
				{@render choice('color')}
			</div>
		</Section>
	</Card>
	<div data-stock-section="compatibility" tabindex="-1">
		<Card padding="sm">
			<Section title={STOCK_FIELDS.compatibility} icon={Link2} region>
				{@render flashable('compatibility', compatibility)}
			</Section>
		</Card>
	</div>
	<Card padding="sm">
		<Section title={STOCK_FIELDS.note} icon={NotebookPen} region>
			<label class="visually-hidden" for="stock-note">{STOCK_FIELDS.note}</label>
			{@render flashable('note', note)}
		</Section>
	</Card>
</div>

<style>
	details {
		font-size: var(--text-sm);
	}
	summary {
		color: var(--accent-text);
		cursor: pointer;
	}
	details p {
		overflow: auto;
		max-height: 30dvh;
		overflow-wrap: anywhere;
		white-space: pre-wrap;
		margin: var(--space-2) 0 0;
		padding: var(--space-2);
		background: var(--surface-2);
		border-radius: var(--radius-md);
	}

	.visually-hidden {
		position: absolute;
		clip-path: inset(50%);
	}
	.fields {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	/* Fields side by side as far as the panel is wide: no width queries, the grid decides. */
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 10rem), 1fr));
		gap: var(--space-2) var(--space-3);
	}
	.flashable {
		overflow-wrap: anywhere;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
		border-radius: var(--radius-md);
	}
	/* Taken from another computer: a short highlight (spec 6.2). */
	.flash {
		animation: flash var(--duration-flash) var(--ease-out);
	}
	@keyframes flash {
		from {
			background: var(--warning-soft);
			box-shadow: 0 0 0 var(--space-1) var(--warning-soft);
		}
	}
</style>
