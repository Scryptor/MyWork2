<script lang="ts">
	import { tick } from 'svelte';
	import ArrowRightLeft from '@lucide/svelte/icons/arrow-right-left';
	import Banknote from '@lucide/svelte/icons/banknote';
	import Clock from '@lucide/svelte/icons/clock';
	import CreditCard from '@lucide/svelte/icons/credit-card';
	import type { PaymentMethod } from '$api/PaymentMethod';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { formatTime, readTime } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import { paymentMethods } from '#lib/ui/payment-methods.js';
	import Button from '#lib/ui/Button.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	let {
		method = $bindable(),
		time = $bindable(),
		disabled = false
	}: {
		method: PaymentMethod | null;
		time: string | null;
		disabled?: boolean;
	} = $props();

	const t = ru.order.payments;
	const icons = { cash: Banknote, card: CreditCard, transfer: ArrowRightLeft };
	const methods = paymentMethods.map((method) => ({ ...method, icon: icons[method.value] }));

	async function setTime() {
		time = formatTime(serverClock.now());
		await tick();
		const input = document.getElementById('issue-payment-time') as HTMLInputElement | null;
		input?.focus();
		input?.select();
	}
</script>

<div class="methods {method ?? ''}">
	<div class="heading">
		<span>{t.method} <span class="required" aria-hidden="true">*</span></span>
		{#if time === null}
			<Button size="sm" variant="ghost" icon={Clock} onclick={setTime} {disabled}
				>{t.setTime}</Button
			>
		{/if}
	</div>
	<SegmentedControl
		label={t.method}
		options={methods}
		bind:value={method}
		required
		hint={method ? undefined : t.chooseMethod}
		{disabled}
	/>
</div>
{#if time !== null}
	<div class="time">
		<TextInput
			id="issue-payment-time"
			label={t.time}
			bind:value={() => time ?? '', (value) => (time = value)}
			{disabled}
			inputmode="numeric"
			placeholder="ЧЧ:ММ"
			maxlength={5}
			error={readTime(time) ? undefined : ru.fields.timeError}
			onblur={() => {
				if (time !== null) time = readTime(time) ?? time;
			}}
		/>
		<Button onclick={() => (time = null)} {disabled}>{t.atIssue}</Button>
	</div>
{/if}

<style>
	.methods {
		display: grid;
		gap: var(--space-1);
		min-width: 0;
	}
	.cash {
		--method-color: var(--success-text);
	}
	.required {
		color: var(--danger-text);
	}
	.card {
		--method-color: var(--info-text);
	}
	.transfer {
		--method-color: var(--warning-text);
	}
	.heading {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-1);
		color: var(--text-2);
		font-size: var(--text-sm);
		font-weight: 500;
	}
	.heading :global(button) {
		padding-inline: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
		font-weight: 400;
	}
	.methods :global([role='radiogroup']) {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
	.methods :global(label) {
		height: auto;
		min-height: var(--control-md);
		padding: var(--space-1);
		justify-content: center;
	}
	.methods :global(label svg) {
		width: var(--text-xl);
		height: var(--text-xl);
		flex: none;
		color: var(--text-3);
	}
	.methods :global(label:has(:checked)) {
		font-weight: 600;
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.methods :global(label:has(:checked) svg) {
		color: var(--method-color);
		stroke-width: 2;
	}
	.time {
		display: flex;
		gap: var(--space-2);
		align-items: end;
	}
	:global([data-width='xs']) .methods :global(label) {
		flex-direction: column;
		gap: var(--space-1);
		min-height: var(--touch-target);
		font-size: var(--text-sm);
	}
</style>
