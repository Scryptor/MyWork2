<script lang="ts">
	import type { PriceAdjustment } from '$api/PriceAdjustment';
	import { currencySymbol } from '#lib/format/currency.svelte.js';
	import {
		adjustmentAmount,
		adjustmentText,
		convertAdjustment,
		formatMoney,
		maxAdjustmentBps
	} from '#lib/format/money.js';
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
	const abovePrice = $derived(
		!urgency && !invalid && price != null && 'amount' in shown && shown.amount > price
	);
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
	const converted = $derived(invalid ? null : convertAdjustment(value, price ?? null, urgency));
	const hint = $derived.by(() => {
		if (invalid || price === undefined) return;
		if (!converted) return price ? `${t.conversionLimit} ${t.clearToSwitch}` : t.priceToSwitch;
		if ('amount' in converted)
			return price === null ? t.pendingAmount : formatMoney(converted.amount);
	});
	const percentTitle = $derived.by(() => {
		if (price == null || !converted || !('percent_bps' in converted)) return;
		const rounded = adjustmentAmount(converted, price);
		if ('amount' in value && rounded !== value.amount)
			return t.roundedAdjustment(adjustmentText(converted), formatMoney(rounded));
	});
	function change(toPercent: boolean) {
		if (toPercent !== percent && converted) value = converted;
	}
</script>

{#key percent}
	<MoneyInput
		{id}
		{label}
		{disabled}
		{hint}
		error={error ?? (abovePrice ? t.discountAbovePrice : undefined)}
		nullable={false}
		bind:invalid={() => invalid, validate}
		help={price === undefined ? [t.clientDiscountHint, t.clearToSwitch] : t.percentHint}
		max={percent ? maxAdjustmentBps(urgency) : undefined}
		rangeError={percent && !urgency ? t.percentRange : undefined}
		bind:value={() => ('amount' in shown ? shown.amount : shown.percent_bps), enter}
	>
		{#snippet suffix()}
			<div class="units">
				<button
					type="button"
					disabled={disabled || (percent && !converted)}
					aria-label={t.moneyUnit(label)}
					aria-pressed={!percent}
					onclick={() => change(false)}>{currencySymbol()}</button
				>
				<button
					type="button"
					disabled={disabled || (!percent && !converted)}
					aria-label={t.percentUnit(label)}
					title={percentTitle}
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
