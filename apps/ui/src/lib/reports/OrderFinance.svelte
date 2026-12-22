<script lang="ts">
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import { untrack } from 'svelte';
	import type { FinanceHistory } from '$api/FinanceHistory';
	import type { OrderFinance } from '$api/OrderFinance';
	import type { OrderReport } from '$api/OrderReport';
	import type { OrderReportQuery } from '$api/OrderReportQuery';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { previewOrderFinance, saveOrderFinance } from '#lib/api/reports.js';
	import { app } from '#lib/app/context.svelte.js';
	import { readStorage, writeStorage } from '#lib/design/storage.js';
	import { formatDate } from '#lib/format/date.js';
	import { formatMoney } from '#lib/format/money.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import DateInput from '#lib/ui/DateInput.svelte';
	import FinanceDistribution from './FinanceDistribution.svelte';
	import FinanceExpenses from './FinanceExpenses.svelte';
	import {
		changedRule,
		changesPast,
		draftError,
		editRule,
		historyKey,
		historyWithDraft,
		makeDraft,
		percent,
		periodOn,
		rangeLabel,
		type Draft
	} from './finance.js';

	let {
		finance,
		query,
		today,
		onpreview,
		oneditstate,
		onreload
	}: {
		finance: OrderFinance;
		query: OrderReportQuery;
		today: string;
		onpreview?: (report: OrderReport | null) => void;
		oneditstate?: (dirty: boolean, saving: boolean) => void;
		onreload?: (saved?: OrderReport) => void;
	} = $props();

	const t = ru.reports.finance;
	const id = $props.id();
	const storageKey = 'mw.reports.finance.expanded';
	let expanded = $state(readStorage(storageKey) === '1');
	function toggle() {
		expanded = !expanded;
		writeStorage(storageKey, expanded ? '1' : '0');
	}

	function prepare(source: OrderFinance) {
		return makeDraft(
			source.history ?? {
				version: 0,
				rules: [],
				reserves: source.periods.flatMap((p) => p.reserves)
			},
			query,
			today
		);
	}
	// Пока идёт редактирование, сохраняем исходную версию даже при обновлении отчёта по сети.
	let origin = $state.raw(untrack(() => finance));
	let draft = $state<Draft>(untrack(() => prepare(finance)));
	let preview = $state.raw<OrderReport | null>(null);
	let problem = $state<string | null>(null);
	let conflict = $state(false);
	let confirmed = $state(false);
	let saving = $state(false);
	let attempt = $state(0);
	let acknowledged = $state('');
	const base = $derived(origin.history);
	const invalid = $derived(base ? draftError(draft) : null);
	const next = $derived(base ? historyWithDraft(base, query, draft) : null);
	const dirty = $derived(!!base && !!next && (!!invalid || historyKey(base) !== historyKey(next)));
	const past = $derived(!!base && !!next && changesPast(base, next, today));
	const requestKey = $derived(dirty && !invalid ? JSON.stringify(next) : '');
	const stale = $derived(conflict || (dirty && finance.history?.version !== base?.version));
	const ready = $derived(
		!stale && !!requestKey && requestKey === acknowledged && !!preview?.finance
	);
	const current = $derived(ready && preview?.finance ? preview.finance : finance);
	const multiple = $derived(current.periods.length > 1);
	const selected = $derived(draft.rule.start ?? today);
	const part = $derived.by(() => {
		if (!base) return current.periods[0];
		// Если правило назначено до начала отчёта, покажем ту часть, которая попала в него.
		const first = query.from;
		if (first && selected < first) {
			if (base.rules.some((r) => r.start > selected && r.start <= first)) return undefined;
			return periodOn(current.periods, first);
		}
		return periodOn(current.periods, selected);
	});
	const points = $derived([
		{ value: 0, label: t.common },
		...app.points
			.filter((p) => !p.archived || draft.reserves.some((r) => r.point_id === p.id))
			.map((p) => ({ value: p.id, label: p.archived ? ru.order.pointArchived(p.name) : p.name }))
	]);
	const canEdit = $derived(!!base && !!finance.history && !draft.remove);
	const disabled = $derived(saving || stale);

	function reset() {
		origin = finance;
		draft = prepare(finance);
		confirmed = false;
		problem = null;
		conflict = false;
	}
	function choose(start: string | null) {
		if (start && base && !changedRule(base, draft.rule)) draft.rule = editRule(base, start);
		else draft.rule.start = start;
	}
	function remove(start: string) {
		choose(start);
		draft.remove = true;
	}
	function fail(e: unknown) {
		conflict = e instanceof ApiError && e.status === 409;
		problem = errorReason(e);
	}
	function reload() {
		reset();
		onreload?.();
	}
	async function save() {
		if (!next || !ready || !preview?.finance || saving || (past && !confirmed)) return;
		const submitted = preview;
		const calculation = preview.finance;
		saving = true;
		problem = null;
		try {
			const history = await saveOrderFinance({ history: next, confirm_past: past && confirmed });
			reset();
			// Если после записи прервётся связь, на экране останется подтверждённый расчёт.
			onreload?.({ ...submitted, finance: { ...calculation, history } });
		} catch (e) {
			fail(e);
		} finally {
			saving = false;
		}
	}

	$effect(() => {
		if (dirty || origin === finance) return;
		if (base && base.version === finance.history?.version) return;
		untrack(reset);
	});
	$effect(() => {
		oneditstate?.(dirty, saving);
	});
	$effect(() => {
		onpreview?.(ready ? preview : null);
	});
	$effect(() => () => {
		oneditstate?.(false, false);
		onpreview?.(null);
	});
	// Подтверждение относится к конкретной правке и дню. Повторный запрос с ними его сохраняет.
	const confirmationKey = $derived(today + requestKey);
	$effect(() => {
		void confirmationKey;
		confirmed = false;
	});
	$effect(() => {
		const key = requestKey;
		const ask = query;
		const source = finance;
		void attempt;
		preview = null;
		acknowledged = '';
		problem = null;
		conflict = false;
		if (!key || !source.history || source.history.version !== base?.version) return;
		const controller = new AbortController();
		const timer = setTimeout(async () => {
			try {
				const result = await previewOrderFinance(
					ask,
					{ history: JSON.parse(key) as FinanceHistory, confirm_past: false },
					controller.signal
				);
				if (!controller.signal.aborted) {
					preview = result;
					acknowledged = key;
				}
			} catch (e) {
				if (!controller.signal.aborted) fail(e);
			}
		}, 220);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});
</script>

<section class="finance" aria-label={t.title}>
	<button
		type="button"
		class="summary"
		aria-controls={id}
		aria-expanded={expanded}
		onclick={toggle}
	>
		<span class="caption"><ChevronRight size={16} />{t.title}</span>
		<span class="range">{rangeLabel(query)}</span>
		<span class="expense"
			>{t.expenses} <strong class="num">{formatMoney(current.expenses)}</strong></span
		>
		<span class="left" class:negative={current.workshop < 0}>
			{current.workshop < 0 ? t.loss : t.left}
			<strong class="num">{formatMoney(current.workshop)}</strong>
		</span>
	</button>

	<div {id} hidden={!expanded}>
		{#if expanded}
			{#if multiple}
				<div class="periods">
					<h3>{t.periods}</h3>
					<p>{t.mixed}</p>
					{#each current.periods as p (p.from)}
						<details>
							<summary>
								<span>{rangeLabel(p)} · {p.mode === 'orders' ? t.orders : t.shares}</span>
								<strong class="num">{ru.reports.workshop} {formatMoney(p.workshop)}</strong>
							</summary>
							<dl>
								<div>
									<dt>{t.earned}</dt>
									<dd class="num">{formatMoney(p.profit)}</dd>
								</div>
								{#each p.costs.filter((c) => c.included) as c (c.category)}
									<div>
										<dt>{c.category}</dt>
										<dd class="num">{formatMoney(c.amount)}</dd>
									</div>
								{/each}
								{#each p.reserves as r (r)}
									<div>
										<dt>
											{r.name} · {formatDate(r.day)}
											{#if query.service_point_id === undefined}
												· {points.find((p) => p.value === r.point_id)?.label ??
													ru.order.pointNumber(r.point_id)}
											{/if}
										</dt>
										<dd class="num">{formatMoney(r.amount)}</dd>
									</div>
								{/each}
								{#if p.mode === 'shares'}
									<div>
										<dt>{t.net}</dt>
										<dd class="num">{formatMoney(Math.max(0, p.after_expenses))}</dd>
									</div>
								{/if}
								{#each p.payouts as item (item)}
									<div>
										<dt>{item.name}{item.bps === null ? '' : ' · ' + percent(item.bps)}</dt>
										<dd class="num">{formatMoney(item.amount)}</dd>
									</div>
								{/each}
								<div>
									<dt>{p.mode === 'shares' ? t.payToMembers : t.payToMasters}</dt>
									<dd class="num">{formatMoney(p.paid)}</dd>
								</div>
							</dl>
						</details>
					{/each}
				</div>
			{/if}
			{#if canEdit || (!multiple && !draft.remove)}
				{#if !part && base && !invalid && (!dirty || ready)}<p class="active">{t.outside}</p>{/if}
				{#if multiple && part}<h3 class="active">{t.editingPeriod(rangeLabel(part))}</h3>{/if}
				<div class="split">
					<div>
						<FinanceExpenses
							bind:draft
							period={part}
							{query}
							{today}
							categories={finance.categories}
							{multiple}
							{points}
							editable={canEdit}
							{disabled}
						/>
					</div>
					<div>
						<FinanceDistribution
							bind:rule={draft.rule}
							period={part}
							editable={canEdit}
							waiting={!part || (dirty && !ready)}
							{disabled}
						/>
					</div>
				</div>
			{/if}
			{#if canEdit}
				<div class="rule">
					<div class="date">
						{#key draft}
							<DateInput
								label={t.dateLabel}
								bind:value={() => draft.rule.start, choose}
								bind:invalid={draft.rule.invalid}
								{today}
								{disabled}
							/>
						{/key}
					</div>
					<p>{t.everyPoint}</p>
					{#if base?.rules.length}
						<details class="history">
							<summary>{t.schedule} · {base.rules.length}</summary>
							{#each [...base.rules].reverse() as r (r.start)}
								<div class="history-row">
									<div>
										<strong
											>{t.since(formatDate(r.start))} · {r.mode === 'shares'
												? t.shares
												: t.orders}</strong
										>
										{#if r.mode === 'shares'}
											<p>{r.participants.map((p) => p.name + ' ' + percent(p.bps)).join(' · ')}</p>
										{/if}
										{#if r.categories.length}<p>{r.categories.join(' · ')}</p>{/if}
									</div>
									<Button size="sm" disabled={dirty || saving} onclick={() => choose(r.start)}
										>{t.selectRule}</Button
									>
									<Button
										size="sm"
										variant="ghost"
										disabled={dirty || saving}
										onclick={() => remove(r.start)}>{t.deleteRule}</Button
									>
								</div>
							{/each}
						</details>
					{/if}
				</div>
			{:else if draft.remove}
				<p class="removing">{t.deleting(formatDate(selected))}</p>
			{/if}
		{/if}
	</div>
	{#if dirty}
		<div class="actions">
			<div class="status">
				{#if saving}
					<strong role="status">{ru.save.saving}</strong>
				{:else if stale}
					<span role="alert">{t.conflict}</span>
					<Button size="sm" onclick={reload}>{t.reload}</Button>
				{:else if invalid || problem}
					<span role="alert">{invalid ?? problem}</span>
					{#if problem && !invalid && !ready}<Button size="sm" onclick={() => attempt++}
							>{ru.common.retry}</Button
						>{/if}
				{:else}
					<strong role="status">{ready ? t.draft : t.pending}</strong>
					<p>{t.unsaved}</p>
				{/if}
				{#if past && !stale}
					<Checkbox label={t.confirm} bind:checked={confirmed} disabled={saving} />
				{/if}
			</div>
			<div class="buttons">
				<Button disabled={saving} onclick={reset}>{t.cancel}</Button>
				<Button
					variant="primary"
					busy={saving}
					disabled={!ready || saving || (past && !confirmed)}
					onclick={save}>{t.save}</Button
				>
			</div>
		</div>
	{/if}
</section>

<style>
	.finance {
		min-width: 0;
		background: var(--surface);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-md);
	}
	.summary {
		width: 100%;
		display: flex;
		align-items: center;
		gap: var(--space-3) var(--space-5);
		flex-wrap: wrap;
		background: none;
		text-align: left;
		color: var(--text-2);
		border: none;
		cursor: pointer;
		font: inherit;
		padding: var(--space-4);
		border-radius: inherit;
	}
	.summary:hover {
		background: var(--surface-3);
	}
	.summary span {
		display: inline-flex;
		gap: var(--space-2);
		align-items: center;
		flex-wrap: wrap;
	}
	.caption {
		color: var(--text);
		font-weight: 650;
		font-size: var(--text-lg);
	}
	.summary[aria-expanded='true'] .caption :global(svg) {
		transform: rotate(90deg);
	}
	.range {
		font-size: var(--text-sm);
	}
	.expense {
		margin-left: auto;
	}
	.expense strong {
		color: var(--warning-text);
	}
	.left strong {
		font-size: var(--text-xl);
		color: var(--accent-text);
	}
	.negative strong,
	[role='alert'] {
		color: var(--danger-text);
	}
	.split {
		display: grid;
		grid-template-columns: minmax(0, 0.9fr) minmax(0, 1.1fr);
		border-top: 1px solid var(--border);
	}
	.split > div,
	.periods,
	.removing {
		min-width: 0;
		padding: var(--space-4);
	}
	.split > div + div {
		border-inline-start: 1px solid var(--border);
	}
	.rule,
	.actions,
	.history-row {
		display: flex;
		gap: var(--space-3);
		align-items: center;
		flex-wrap: wrap;
		padding: var(--space-3) var(--space-4);
		border-top: 1px solid var(--border);
	}
	.date {
		width: 10rem;
	}
	.rule > p {
		max-width: 23rem;
		flex: 1 1 11rem;
	}
	p,
	.history {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
		line-height: var(--leading-normal);
	}
	.history {
		margin-left: auto;
		max-width: 100%;
	}
	.history[open] {
		width: 100%;
	}
	summary {
		cursor: pointer;
		padding-block: var(--space-2);
		color: var(--accent-text);
		font-weight: 500;
	}
	.history-row {
		padding-inline: 0;
		color: var(--text);
		overflow-wrap: anywhere;
	}
	.history-row > div {
		flex: 1 1 12rem;
	}
	.actions {
		background: var(--surface-3);
		border-radius: 0 0 var(--radius-md) var(--radius-md);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-left: auto;
	}
	.status {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
		flex: 1 1 24rem;
	}
	.status > strong {
		color: var(--accent-text);
	}
	.periods {
		border-top: 1px solid var(--border);
	}
	.periods summary strong {
		float: right;
		color: var(--text);
	}
	h3 {
		margin: 0 0 var(--space-1);
		font-size: var(--text-lg);
	}
	.active {
		padding: 0 var(--space-4) var(--space-2);
	}
	dl {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3);
		margin: 0;
		background: var(--surface-3);
	}
	dl > div {
		display: flex;
		gap: var(--space-2);
		justify-content: space-between;
		overflow-wrap: anywhere;
	}
	dd {
		margin: 0;
	}
	:global([data-width='sm']) .split,
	:global([data-width='xs']) .split {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='sm']) .split > div + div,
	:global([data-width='xs']) .split > div + div {
		border-inline-start: 0;
		border-top: 1px solid var(--border);
	}
	:global([data-width='xs']) .summary {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3);
	}
	:global([data-width='xs']) .summary span:not(.caption) {
		margin-left: 0;
		justify-content: space-between;
	}
	:global([data-width='xs']) .split > div {
		padding: var(--space-3);
	}
	:global([data-width='xs']) .periods summary strong {
		display: block;
		float: none;
	}
</style>
