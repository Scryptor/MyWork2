<script lang="ts">
	import type { OrderPatch } from '$api/OrderPatch';
	import CalendarDays from '@lucide/svelte/icons/calendar-days';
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
		open = $bindable(false)
	}: { editor: OrderEditor; issued: boolean; editable?: boolean; open?: boolean } = $props();
	const t = ru.order.dates;
	const boughtOut = $derived(editor.order.settlement?.kind === 'buyout');
	let today = $state(isoDay(serverClock.now()));
	$effect(() => serverClock.watchDay(app.settings.timezone, (day) => (today = day)));
	const now = $derived(parseLocalDateTime(today) ?? serverClock.now());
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

<span>{ru.order.received(formatRelative(editor.order.received_at, now))}</span>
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
	<Button size="sm" variant="ghost" icon={CalendarDays} onclick={begin}>{t.edit}</Button>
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
