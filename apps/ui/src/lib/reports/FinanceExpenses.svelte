<script lang="ts">
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import Plus from '@lucide/svelte/icons/plus';
	import Pencil from '@lucide/svelte/icons/pencil';
	import X from '@lucide/svelte/icons/x';
	import type { FinancePeriod } from '$api/FinancePeriod';
	import type { OrderReportQuery } from '$api/OrderReportQuery';
	import { app } from '#lib/app/context.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import DateInput from '#lib/ui/DateInput.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import type { Draft } from './finance.js';

	let {
		draft = $bindable(),
		query,
		today,
		period,
		categories,
		editable,
		disabled
	}: {
		draft: Draft;
		query: OrderReportQuery;
		today: string;
		period?: FinancePeriod;
		categories: string[];
		editable: boolean;
		disabled: boolean;
	} = $props();
	const t = ru.reports.finance;
	const costs = $derived(period?.costs.filter((c) => editable || c.included) ?? []);
	const amounts = $derived(new Map(costs.map((c) => [c.category, c.amount])));
	const more = $derived(
		categories.filter((c) => !amounts.has(c) && !draft.rule.categories.includes(c))
	);
	const points = $derived([
		{ value: 0, label: t.common },
		...app.points
			.filter((p) => !p.archived || draft.reserves.some((r) => r.point_id === p.id))
			.map((p) => ({ value: p.id, label: p.archived ? ru.order.pointArchived(p.name) : p.name }))
	]);

	function toggle(category: string, selected: boolean) {
		draft.rule.categories = selected
			? [...draft.rule.categories, category]
			: draft.rule.categories.filter((c) => c !== category);
	}
	function add() {
		const day =
			query.from && today < query.from
				? query.from
				: query.to && today > query.to
					? query.to
					: today;
		draft.reserves.push({
			name: '',
			amount: null,
			point_id: query.service_point_id ?? 0,
			day,
			editing: true,
			invalidDay: false,
			invalidAmount: false
		});
	}
</script>

{#snippet cost(name: string)}
	<div class="line" class:muted={editable && !draft.rule.categories.includes(name)}>
		{#if editable}
			<Checkbox
				label={name}
				{disabled}
				bind:checked={() => draft.rule.categories.includes(name), (on) => toggle(name, on)}
			/>
		{:else}
			<span>{name}</span>
		{/if}
		<strong class="num">{formatMoney(amounts.get(name) ?? 0)}</strong>
	</div>
{/snippet}

<h3>{t.cash}</h3>
{#each costs as item (item.category)}
	{@render cost(item.category)}
{/each}
{#if editable}
	{#each draft.rule.categories.filter((c) => !amounts.has(c)) as name (name)}
		{@render cost(name)}
	{/each}
{/if}
{#if !costs.length && (!editable || !draft.rule.categories.length)}
	<p>{t.noCosts}</p>
{/if}
{#if editable}
	{#if more.length}
		<details>
			<summary>{t.other} · {more.length}</summary>
			{#each more as name (name)}
				{@render cost(name)}
			{/each}
		</details>
	{/if}
	<p>{t.avoidDuplicates}</p>
{/if}

{#if editable || draft.reserves.length}
	<div class="reserve-head">
		<h3>{t.reserves}</h3>
		{#if editable}<Button size="sm" icon={Plus} variant="ghost" {disabled} onclick={add}
				>{t.addReserve}</Button
			>{/if}
	</div>
	{#each draft.reserves as r, i (r)}
		<div class="reserve">
			{#if editable && r.editing}
				<div class="fields">
					<TextInput label={t.reserveName} bind:value={r.name} {disabled} />
					<MoneyInput
						label={t.reserveSum}
						bind:value={r.amount}
						bind:invalid={r.invalidAmount}
						{disabled}
					/>
					<DateInput
						label={t.reserveDay}
						bind:value={r.day}
						bind:invalid={r.invalidDay}
						{today}
						min={query.from}
						max={query.to}
						{disabled}
					/>
					{#if query.service_point_id === undefined && points.length > 1}
						<Select
							label={t.reservePoint}
							items={points}
							bind:value={
								() => r.point_id,
								(id) => {
									r.point_id = id ?? 0;
								}
							}
							{disabled}
						/>
					{/if}
				</div>
				<IconButton
					label={t.collapseReserve}
					icon={ChevronUp}
					size="sm"
					disabled={disabled ||
						!r.name.trim() ||
						!r.day ||
						!r.amount ||
						r.invalidDay ||
						r.invalidAmount}
					onclick={() => {
						r.editing = false;
					}}
				/>
			{:else}
				<div class="label">
					<span>{r.name}</span><small
						>{r.day ? formatDate(r.day) : ''}
						{#if query.service_point_id === undefined}
							· {points.find((p) => p.value === r.point_id)?.label ??
								ru.order.pointNumber(r.point_id)}{/if}
					</small>
				</div>
				<strong class="num">{formatMoney(r.amount ?? 0)}</strong>
				{#if editable}<IconButton
						label={t.editReserve(r.name)}
						icon={Pencil}
						{disabled}
						size="sm"
						onclick={() => {
							r.editing = true;
						}}
					/>{/if}
			{/if}
			{#if editable}<IconButton
					label={t.removeReserve(r.name || String(i + 1))}
					icon={X}
					size="sm"
					{disabled}
					onclick={() => draft.reserves.splice(i, 1)}
				/>{/if}
		</div>
	{/each}
	{#if editable}<p>{t.reserveNote}</p>{/if}
{/if}

<style>
	h3 {
		margin: 0;
		font-size: var(--text-lg);
		font-weight: 650;
	}
	h3:first-child {
		min-height: var(--control-md);
		display: flex;
		align-items: center;
		margin-bottom: var(--space-2);
	}
	.line,
	.reserve-head,
	.reserve {
		display: flex;
		gap: var(--space-2);
		justify-content: space-between;
		align-items: center;
		min-height: var(--control-md);
		overflow-wrap: anywhere;
	}
	.line,
	.reserve {
		padding-block: var(--space-1);
	}
	.line strong,
	.reserve strong {
		margin-left: auto;
	}
	.muted strong,
	summary,
	p,
	small {
		color: var(--text-2);
		font-weight: 400;
	}
	.reserve-head {
		margin-top: var(--space-3);
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
		flex-wrap: wrap;
	}
	.reserve-head h3 {
		margin: 0;
	}
	.fields {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-2);
		flex: 1;
		min-width: 0;
	}
	.label {
		display: grid;
		gap: var(--space-0-5);
	}
	details {
		margin-block: var(--space-2);
	}
	summary {
		cursor: pointer;
	}
	p,
	small {
		font-size: var(--text-sm);
		line-height: var(--leading-normal);
	}
	p {
		margin: var(--space-2) 0 0;
	}
	:global([data-width='xs']) .fields {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
