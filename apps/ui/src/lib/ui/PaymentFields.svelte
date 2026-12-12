<script lang="ts">
	import type { PaymentMethod } from '$api/PaymentMethod';
	import { readTime } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import SegmentedControl from './SegmentedControl.svelte';
	import TextInput from './TextInput.svelte';

	let {
		method = $bindable(),
		time = $bindable(),
		disabled = false,
		id,
		error
	}: {
		method: PaymentMethod;
		time: string;
		disabled?: boolean;
		id?: string;
		error?: string;
	} = $props();

	const t = ru.order.payments;
	const methods = (['cash', 'card', 'transfer'] as const).map((value) => ({
		value,
		label: t.methods[value]
	}));
</script>

<div class="payment">
	<SegmentedControl size="sm" label={t.method} options={methods} bind:value={method} {disabled} />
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
</style>
