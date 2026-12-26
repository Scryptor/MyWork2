<script lang="ts">
	import type { PaymentMethod } from '$api/PaymentMethod';
	import { readTime } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { paymentMethods } from './payment-methods.js';
	import SegmentedControl from './SegmentedControl.svelte';
	import TextInput from './TextInput.svelte';

	let {
		method = $bindable(),
		methodRequired = false,
		time = $bindable(),
		disabled = false,
		id,
		error
	}: {
		method: PaymentMethod | null;
		methodRequired?: boolean;
		time: string;
		disabled?: boolean;
		id?: string;
		error?: string;
	} = $props();

	const t = ru.order.payments;
</script>

<div class="payment">
	<div class="method">
		<SegmentedControl
			size="sm"
			label={t.method}
			options={paymentMethods}
			bind:value={method}
			required={methodRequired}
			hint={methodRequired && !method ? t.chooseMethod : undefined}
			{disabled}
		/>
	</div>
	<div class="time">
		<TextInput
			{id}
			label={t.time}
			bind:value={time}
			{disabled}
			inputmode="numeric"
			placeholder="ЧЧ:ММ"
			maxlength={5}
			error={readTime(time) ? error : ru.fields.timeError}
			onblur={() => (time = readTime(time) ?? time)}
		/>
	</div>
</div>

<style>
	.payment {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: var(--space-3);
	}
	.time {
		min-width: 0;
		flex: 1 1 var(--sidebar-width);
	}
	.method {
		display: flex;
		flex-direction: column-reverse;
		align-items: start;
		gap: var(--space-1);
		min-width: 0;
	}
</style>
