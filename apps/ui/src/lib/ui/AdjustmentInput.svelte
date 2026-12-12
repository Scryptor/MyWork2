<script lang="ts">
	import type { PriceAdjustment } from '$api/PriceAdjustment';
	import { currencySymbol } from '#lib/format/currency.svelte.js';
	import { adjustmentAmount, formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import MoneyInput from './MoneyInput.svelte';

	let {
		id,
		oninvalid,
		label,
		value = $bindable(),
		invalid = $bindable(false),
		price,
		urgency = false,
		disabled = false,
		error
	}: {
		id?: string;
		oninvalid?: () => void;
		label: string;
		value: PriceAdjustment;
		invalid?: boolean;
		price?: number | null;
		urgency?: boolean;
		disabled?: boolean;
		error?: string;
	} = $props();
	const t = ru.order;
	// Пока ввод неверен, оставляем его в поле и снимаем ожидающую запись части числа.
	let held = $state.raw<PriceAdjustment | null>(null);
	const shown = $derived(invalid && held ? held : value);
	const percent = $derived('percent_bps' in shown);
	function validate(bad: boolean) {
		if (bad) {
			held = value;
			oninvalid?.();
		}
		invalid = bad;
	}
	function enter(v: number | null) {
		value = percent ? { percent_bps: v ?? 0 } : { amount: v ?? 0 };
	}
	const amount = $derived(adjustmentAmount(value, price ?? null));
	const hint = $derived(
		price === undefined
			? t.clientDiscountHint
			: percent && !invalid
				? price === null
					? t.pendingAmount
					: formatMoney(amount)
				: undefined
	);
	function change(next: boolean) {
		if (next === percent) return;
		invalid = false;
		value = next ? { percent_bps: 0 } : { amount };
	}
</script>

{#key percent}
	<MoneyInput
		{id}
		{label}
		{disabled}
		{hint}
		{error}
		nullable={false}
		bind:invalid={() => invalid, validate}
		help={price === undefined ? undefined : t.percentHint}
		max={percent ? (urgency ? 2147483647 : 10000) : undefined}
		rangeError={percent && !urgency ? t.percentRange : undefined}
		bind:value={() => ('amount' in shown ? shown.amount : shown.percent_bps), enter}
	>
		{#snippet suffix()}
			<div class="units">
				<button
					type="button"
					{disabled}
					aria-label={t.moneyUnit(label)}
					aria-pressed={!percent}
					onclick={() => change(false)}>{currencySymbol()}</button
				>
				<button
					type="button"
					{disabled}
					aria-label={t.percentUnit(label)}
					aria-pressed={percent}
					onclick={() => change(true)}>%</button
				>
			</div>
		{/snippet}
	</MoneyInput>
{/key}

<style>
	.units {
		display: flex;
		background: var(--surface-2);
		border-radius: var(--radius-sm);
	}
	.units button {
		font: inherit;
		font-size: var(--text-sm);
		border: 0;
		border-radius: var(--radius-sm);
		background: transparent;
		color: var(--text-2);
		min-width: var(--control-sm);
		padding: var(--space-1);
		cursor: pointer;
	}
	.units button[aria-pressed='true'] {
		background: var(--accent);
		color: var(--on-accent);
	}
	.units button:disabled {
		cursor: not-allowed;
	}
</style>
