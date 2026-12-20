<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import type { StockLoadField } from '$api/StockLoadField';
	import type { StockLoadRow } from '$api/StockLoadRow';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { formatMoney, parseMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import { MAX_STOCK_PRICE, MAX_TEXT_CHARS } from '../fields.js';
	import { fields, labels, replaceCell } from './mapping.js';
	import type { ReviewLine } from './decisions.js';

	let {
		line,
		catalog,
		currency,
		onapply,
		onclose
	}: {
		line: ReviewLine;
		catalog: boolean;
		currency: string;
		onapply: (row: StockLoadRow) => void;
		onclose: () => void;
	} = $props();
	const original = untrack(() => line.row);
	const texts = fields.filter((f) => f !== 'price');
	let draft = $state<Partial<Record<StockLoadField, string>>>(
		Object.fromEntries(texts.map((f) => [f, original[f] ?? '']))
	);
	let replacePrice = $state(false);
	let price = $state<number | null>(
		untrack(() => (line.corrected ? parseMoney(original.price ?? '') : (line.review.price ?? null)))
	);
	let invalid = $state(false);
	let dismiss = $state(false);
	let attempted = $state(false);
	let root = $state<HTMLDivElement>();
	let replaced = $state<Partial<Record<StockLoadField, boolean>>>({});
	const dirty = $derived(
		replacePrice ||
			texts.some((field) => draft[field] !== (original[field] ?? '') || replaced[field])
	);

	function problem(field: StockLoadField) {
		const value = draft[field] ?? '';
		if (field === 'sku' && !catalog) return;
		if (field === 'name' && !value.trim()) return 'Введите наименование';
		const limit = field === 'category_path' ? 1000 : MAX_TEXT_CHARS;
		if (Array.from(value.trim()).length > limit) return 'Введите не больше ' + limit + ' знаков';
		return undefined;
	}
	onMount(() => {
		const first = line.review.errors?.[0]?.field;
		if (first && fields.some((f) => f === first))
			void tick().then(() =>
				root?.querySelector<HTMLInputElement>('[data-field="' + first + '"] input')?.focus()
			);
	});
	$effect(() => submitShortcut(() => void apply()));
	async function apply() {
		if (dismiss || !dirty) return;
		attempted = true;
		if (texts.some((field) => problem(field)) || (replacePrice && invalid)) {
			await tick();
			root?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
			return;
		}
		let next = original;
		for (const field of texts) {
			const value = draft[field] ?? '';
			if (value !== (original[field] ?? '') || replaced[field])
				next = replaceCell(next, field, value);
		}
		if (replacePrice)
			next = replaceCell(
				next,
				'price',
				price === null ? '' : formatMoney(price, { currency: null })
			);
		if (next !== original) onapply(next);
		onclose();
	}
	function close() {
		if (dirty) dismiss = true;
		else onclose();
	}
</script>

<Dialog
	title={'Строка ' + original.source_row}
	bind:open={
		() => true,
		(v) => {
			if (!v) close();
		}
	}
	size="lg"
>
	<div class="edit" bind:this={root}>
		{#each texts as field (field)}
			{#if field !== 'sku' || catalog}
				{@const cell = original.cells?.find((c) => c.field === field)}
				<div data-field={field}>
					<TextInput
						label={labels[field]}
						autocomplete="off"
						bind:value={() => draft[field] ?? '', (v) => (draft[field] = v)}
						error={attempted ? problem(field) : undefined}
					/>
					{#if cell && cell.kind !== 'number' && cell.kind !== 'text'}
						<Checkbox
							label="Заменить значением"
							bind:checked={() => replaced[field] ?? false, (v) => (replaced[field] = v)}
						/>
					{/if}
				</div>
			{/if}
		{/each}
		<div data-field="price">
			<Checkbox label="Заменить цену" bind:checked={replacePrice} />
			{#if replacePrice}
				<MoneyInput
					label={labels.price}
					bind:value={price}
					bind:invalid
					{currency}
					max={MAX_STOCK_PRICE}
					error={invalid && attempted
						? 'Укажите цену от 0 до 10 000 000 с точностью до двух знаков'
						: undefined}
				/>
			{:else}
				<div class="stock-load-muted">
					Из источника · {original.price || '—'}
					{original.cells?.find((c) => c.field === 'price')?.currency ?? ''}
				</div>
			{/if}
		</div>
	</div>
	{#snippet footer()}
		<div class="buttons">
			<Button onclick={close}>{ru.common.cancel}</Button>
			<Button variant="primary" onclick={apply} disabled={!dirty}>Применить исправления</Button>
		</div>
	{/snippet}
</Dialog>
<ConfirmDialog
	bind:open={dismiss}
	title="Отменить исправления?"
	description="Изменения этой строки пропадут."
	confirmLabel="Не сохранять"
	onconfirm={onclose}
/>

<style>
	.edit {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 15rem), 1fr));
		align-items: start;
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	.buttons {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
		justify-content: flex-end;
	}
	.buttons :global(.btn) {
		white-space: normal;
		height: auto;
		max-width: 100%;
		min-height: var(--control-md);
		padding-block: var(--space-1);
	}
	:global([data-width='xs']) .edit :global(:is(.row, .mw-box)),
	:global([data-width='xs']) .buttons :global(.btn) {
		min-height: var(--touch-target);
	}
</style>
