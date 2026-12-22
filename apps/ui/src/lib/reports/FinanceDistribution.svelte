<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import X from '@lucide/svelte/icons/x';
	import type { FinancePeriod } from '$api/FinancePeriod';
	import { listMasters } from '#lib/api/masters.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import { percent, type Draft } from './finance.js';

	let {
		rule = $bindable(),
		period,
		editable,
		waiting,
		disabled
	}: {
		rule: Draft['rule'];
		period?: FinancePeriod;
		editable: boolean;
		waiting: boolean;
		disabled: boolean;
	} = $props();
	const t = ru.reports.finance;
	const mode = $derived(editable ? rule.mode : (period?.mode ?? 'orders'));
	const shares = $derived(mode === 'shares');
	const modes = [
		{ value: 'orders' as const, label: t.orders },
		{ value: 'shares' as const, label: t.shares }
	];
	const remainder = $derived(
		10000 - rule.participants.reduce((total, x) => total + (x.bps ?? 0), 0)
	);
	const base = $derived(period?.after_expenses ?? 0);
	let suggestions = $state.raw<{ value: string }[]>([]);
	$effect(() => {
		if (!editable || !shares) return;
		let current = true;
		listMasters().then(
			(list) => {
				if (current)
					suggestions = Array.from(new Set(list.map((m) => m.display_name)), (value) => ({
						value
					}));
			},
			() => {}
		);
		return () => {
			current = false;
		};
	});

	function add() {
		rule.participants.push({ name: '', bps: null, invalid: false });
	}
	function amount(value?: number) {
		return waiting || value === undefined ? '—' : formatMoney(value);
	}
</script>

<div class="head">
	<h3>{t.distribution}</h3>
	{#if editable}
		<SegmentedControl
			size="sm"
			label={t.mode}
			{disabled}
			options={modes}
			bind:value={
				() => rule.mode,
				(next) => {
					rule.mode = next;
					if (next === 'shares' && !rule.participants.length) add();
				}
			}
		/>
	{:else}
		<span>{shares ? t.shares : t.orders}</span>
	{/if}
</div>

{#if shares}
	<div class="line">
		<span>{t.net}</span><strong class="num">{amount(Math.max(0, base))}</strong>
	</div>
{/if}
{#if shares && editable}
	{#each rule.participants as member, i (member)}
		<div class="member">
			<Combobox
				label={t.member(i + 1)}
				items={suggestions}
				allowCustom
				bind:value={member.name}
				{disabled}
			/>
			<MoneyInput
				label={t.share(i + 1)}
				currency="%"
				rangeError={t.shareError}
				bind:value={member.bps}
				bind:invalid={member.invalid}
				{disabled}
			/>
			<strong class="num calculated">{amount(period?.payouts[i]?.amount)}</strong>
			<IconButton
				label={t.removeMember(member.name || String(i + 1))}
				icon={X}
				size="sm"
				{disabled}
				onclick={() => rule.participants.splice(i, 1)}
			/>
		</div>
	{/each}
	<Button icon={Plus} size="sm" variant="ghost" {disabled} onclick={add}>{t.addMember}</Button>
{:else}
	{#each period?.payouts ?? [] as payout (payout)}
		<div class="line">
			<span
				>{payout.name}
				<span class="rate">{payout.bps === null ? t.differentRates : percent(payout.bps)}</span
				></span
			>
			<strong class="num">{amount(payout.amount)}</strong>
		</div>
	{/each}
{/if}
<div class="line">
	<span>{shares ? t.payToMembers : t.payToMasters}</span><strong class="num"
		>{amount(period?.paid)}</strong
	>
</div>
<div class="line balance" class:negative={(period?.workshop ?? 0) < 0}>
	<span
		>{(period?.workshop ?? 0) < 0 ? t.loss : ru.reports.workshop}
		{#if shares && editable && remainder >= 0 && base >= 0}<span class="rate"
				>{percent(remainder)}</span
			>{/if}
	</span>
	<strong class="num">{amount(period?.workshop)}</strong>
</div>
{#if !waiting && base > 0 && period && period.workshop >= 0}
	<div class="bar" aria-hidden="true">
		{#each period.payouts as item, i (item)}
			{#if item.amount > 0}<span
					class:alternate={shares && i % 2 === 1}
					style:flex-grow={item.amount}
				></span>{/if}
		{/each}
		{#if period.workshop > 0}<span class="own" style:flex-grow={period.workshop}></span>{/if}
	</div>
{/if}
<p>{shares ? t.byShares : t.byOrders}</p>

<style>
	.head,
	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.head {
		margin-bottom: var(--space-3);
	}
	h3 {
		margin: 0;
		font-size: var(--text-lg);
		font-weight: 650;
	}
	.line {
		min-height: var(--control-md);
		padding-block: var(--space-1);
		overflow-wrap: anywhere;
	}
	.line strong,
	.calculated {
		margin-left: auto;
	}
	.member {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(5rem, 6.5rem) minmax(4rem, auto) auto;
		align-items: end;
		gap: var(--space-2);
		margin-bottom: var(--space-2);
	}
	.calculated {
		min-height: var(--control-md);
		display: flex;
		align-items: center;
		overflow-wrap: anywhere;
		max-width: 12rem;
	}
	.rate {
		margin-left: var(--space-2);
		font-weight: 400;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.balance {
		font-weight: 600;
		margin-top: var(--space-2);
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	.balance strong {
		color: var(--accent-text);
		font-size: var(--text-xl);
	}
	.negative strong {
		color: var(--danger-text);
	}
	.bar {
		display: flex;
		gap: 2px;
		height: var(--space-2);
		border-radius: var(--radius-full);
		overflow: hidden;
		margin-block: var(--space-2);
	}
	.bar span {
		background: var(--chart-3);
	}
	.bar .own {
		background: var(--chart-1);
	}
	.bar .alternate {
		background: var(--chart-2);
	}
	p {
		font-size: var(--text-sm);
		line-height: var(--leading-normal);
		color: var(--text-2);
		margin: var(--space-3) 0 0;
	}
	:global([data-width='xs']) .member {
		grid-template-columns: minmax(0, 1fr) 5.5rem auto;
	}
	:global([data-width='xs']) .calculated {
		grid-row: 2;
		grid-column: 1/3;
		min-height: auto;
	}
</style>
