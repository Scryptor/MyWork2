<script lang="ts">
	import type { OrderPatch } from '$api/OrderPatch';
	import CalendarDays from '@lucide/svelte/icons/calendar-days';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import { tick } from 'svelte';
	import Popover from '#lib/ui/Popover.svelte';
	import { errorReason } from '#lib/api/client.js';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { app } from '#lib/app/context.svelte.js';
	import { isConflict } from '#lib/app/entity-editor.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import {
		dayNumber,
		formatDay,
		formatRelative,
		isoDay,
		localDateTimeValue,
		parseLocalDateTime,
		replaceDay
	} from '#lib/format/date.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import DateInput from '#lib/ui/DateInput.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import OrderDateTime from '#lib/ui/OrderDateTime.svelte';
	import type { OrderEditor } from './editor.svelte.js';
	import { datesBase, saveOrderDates, type DatesBase } from './order-dates.js';
	import { handoffLabel } from './view.js';

	let {
		editor,
		issued,
		editable = false,
		compact = false,
		iconOnly = false,
		pointName = '',
		open = $bindable(false)
	}: {
		editor: OrderEditor;
		issued: boolean;
		editable?: boolean;
		open?: boolean;
		compact?: boolean;
		iconOnly?: boolean;
		pointName?: string;
	} = $props();
	const t = ru.order.dates;
	let details = $state(false);
	const boughtOut = $derived(editor.order.settlement?.kind === 'buyout');
	let today = $state(isoDay(serverClock.now()));
	$effect(() => serverClock.watchDay(app.settings.timezone, (day) => (today = day)));
	const now = $derived(parseLocalDateTime(today) ?? serverClock.now());
	const accepted = $derived(formatRelative(editor.order.received_at, now));
	const issuedAt = $derived(
		editor.order.issued_at ? parseLocalDateTime(editor.order.issued_at) : null
	);
	const elapsed = $derived(issuedAt ? dayNumber(now) - dayNumber(issuedAt) : null);
	let busy = $state(false);
	let error = $state('');
	let base = $state.raw<DatesBase | null>(null);
	let received = $state<string | null>(null);
	let handed = $state<string | null>(null);
	let issuedTime = $state('');
	let badTime = $state(false);
	const issuedValue = $derived(handed ? replaceDay(issuedTime, handed) : null);
	let badReceived = $state(false);
	let badHanded = $state(false);
	const reversed = $derived(received && handed && received > handed);
	const canSave = $derived(
		!!received && !badReceived && !badHanded && !(handed && badTime) && !reversed
	);
	const dayOf = (moment: string | null) => {
		const value = moment && parseLocalDateTime(moment);
		return value ? isoDay(value) : null;
	};
	function begin() {
		base = datesBase(editor);
		received = dayOf(base.order.received_at);
		handed = dayOf(base.order.issued_at);
		// Для выдачи без даты полночь могла бы оказаться раньше приёма в этот день.
		issuedTime = base.order.issued_at ?? localDateTimeValue({ ...serverClock.now(), second: 0 });
		badReceived = badHanded = badTime = false;
		error = '';
		open = true;
	}
	$effect(() => {
		if (!editable) open = false;
		else if (open) return submitShortcut(() => void save());
	});
	async function save() {
		if (!editable || !canSave || !received || !base || busy) return;
		const patch: OrderPatch = {};
		if (received !== dayOf(base.order.received_at))
			patch.received_at = replaceDay(base.order.received_at, received);
		if (issuedValue !== base.order.issued_at) patch.issued_at = issuedValue;
		if (!Object.keys(patch).length) {
			open = false;
			return;
		}
		busy = true;
		error = '';
		try {
			await saveOrderDates(editor, base, patch);
			open = false;
		} catch (e) {
			if (isConflict(e)) {
				begin();
				error = t.stale;
			} else error = errorReason(e);
		} finally {
			busy = false;
		}
	}
</script>

{#snippet summary()}
	<span>{ru.order.received(accepted)}</span>
	<span class="person">
		{handoffLabel(ru.orders.receiver, editor.order.received_by, editor.order.received_at)}
	</span>
	{#if boughtOut}
		<span>{ru.order.issueOutcomes.buyout}</span>
	{:else if issuedAt}
		<span class="issued">
			<time datetime={isoDay(issuedAt)}>{t.issuedOn(formatDay(issuedAt), issued)}</time>
			{#if elapsed !== null && elapsed >= 0}
				<Badge tone="accent"
					>{elapsed === 0
						? ru.period.today
						: t.daysAgo(countLabel(elapsed, ru.period.dayForms))}</Badge
				>
			{/if}
		</span>
	{/if}
	{#if !boughtOut}
		<span class="person">
			{handoffLabel(ru.orders.issuer, editor.order.issued_by, editor.order.issued_at)}
		</span>
	{/if}
	{#if editable}
		<Button
			size="sm"
			variant="ghost"
			icon={CalendarDays}
			onclick={async () => {
				if (details) {
					details = false;
					await tick();
				}
				if (editable) begin();
			}}>{t.edit}</Button
		>
	{/if}
{/snippet}

{#if compact}
	<Popover bind:open={details} label={t.details}>
		{#snippet trigger(props)}
			<!-- В WebKit клик не фокусирует кнопку. Сохраняем её для возврата после сведений и правки. -->
			<button
				{...props}
				onclickcapture={(event) => event.currentTarget.focus({ preventScroll: true })}
				type="button"
				class="date-trigger"
				title={t.details}
				aria-label="{t.details} · {t.accepted(accepted)}"
			>
				<CalendarDays size={14} aria-hidden="true" />
				{#if !iconOnly}<span>{t.accepted(accepted)}</span>{/if}
				<ChevronDown size={14} aria-hidden="true" />
			</button>
		{/snippet}
		<div class="details num">
			{#if pointName}<strong>{pointName}</strong>{/if}
			{@render summary()}
		</div>
	</Popover>
{:else}
	{@render summary()}
{/if}
{#if editable}
	<Dialog bind:open title={t.title} size="sm" dismissible={!busy}>
		<div class="dates">
			<DateInput
				label={t.received}
				required
				bind:value={received}
				bind:invalid={badReceived}
				max={today}
				disabled={busy}
			/>
			{#if issued || base?.order.issued_at}
				<DateInput
					label={t.issued}
					bind:value={handed}
					bind:invalid={badHanded}
					max={today}
					disabled={busy}
				/>
				{#if issuedValue}
					<OrderDateTime
						timeOnly
						label={t.issued}
						bind:value={() => issuedValue ?? issuedTime, (next) => (issuedTime = next)}
						bind:invalid={badTime}
						disabled={busy}
					/>
				{/if}
			{/if}
			{#if error || reversed}<Callout tone="danger">{error || t.range}</Callout>{/if}
			<span class="muted">{t.hint}</span>
		</div>
		{#snippet footer()}
			<Button disabled={busy} onclick={() => (open = false)}>{ru.common.cancel}</Button>
			<Button
				variant="primary"
				shortcut="Mod+Enter"
				{busy}
				disabled={!canSave}
				onclick={() => void save()}>{t.save}</Button
			>
		{/snippet}
	</Dialog>
{/if}

<style>
	.date-trigger {
		display: inline-flex;
		align-items: center;
		flex: none;
		gap: var(--space-1);
		min-height: var(--control-md);
		padding-inline: var(--space-1-5);
		border: 0;
		border-radius: var(--radius-md);
		font: inherit;
		color: var(--text-2);
		background: transparent;
		white-space: nowrap;
		cursor: pointer;
	}
	.date-trigger:hover,
	.date-trigger[aria-expanded='true'] {
		background: var(--surface-3);
		color: var(--text);
	}
	.details {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-2);
		max-width: 22rem;
		max-height: 65vh;
		overflow-y: auto;
		overflow-wrap: anywhere;
	}
	.person {
		overflow-wrap: anywhere;
	}
	.issued {
		display: inline-flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-1-5);
		color: var(--text-2);
	}
	.dates {
		display: grid;
		gap: var(--space-3);
	}
	.muted {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
