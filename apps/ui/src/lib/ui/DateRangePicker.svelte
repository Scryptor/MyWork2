<script lang="ts">
	import CalendarDays from '@lucide/svelte/icons/calendar-days';
	import CalendarRange from '@lucide/svelte/icons/calendar-range';
	import Check from '@lucide/svelte/icons/check';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import X from '@lucide/svelte/icons/x';
	import { Popover } from 'bits-ui';
	import { untrack } from 'svelte';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { dayNumber, formatDate, formatDateRange, parseLocalDateTime } from '#lib/format/date.js';
	import { countLabel } from '#lib/format/plural.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from './Button.svelte';
	import DateInput from './DateInput.svelte';
	import CalendarGrid from './CalendarGrid.svelte';
	import { periodRange, REPORT_PERIODS, type PeriodKind } from './period.js';

	let {
		kind,
		from,
		to,
		today,
		title = ru.period.label,
		onchange
	}: {
		kind: PeriodKind;
		from: string | null;
		to: string | null;
		today: string;
		title?: string;
		onchange: (kind: PeriodKind, from: string | null, to: string | null) => void;
	} = $props();

	const t = ru.period;
	const committed = $derived(kind === 'custom' ? [from, to] : periodRange(kind, today));
	const description = $derived.by(() => {
		const [start, end] = committed;
		if (start && end) return formatDateRange(start, end);
		if (start) return t.openFrom(formatDate(start));
		if (end) return t.openTo(formatDate(end));
		return t.all;
	});
	const triggerText = $derived(kind === 'custom' ? description : t[kind]);
	const triggerName = $derived(
		`${t.label}: ${triggerText}${triggerText === description ? '' : `, ${description}`}`
	);
	let open = $state(false);
	let trigger = $state<HTMLButtonElement | null>(null);
	let outside = false;
	let calendarVersion = $state(0);
	let draft = $state<PeriodKind>('custom');
	let start = $state<string | null>(null);
	let end = $state<string | null>(null);
	let anchor = $state('');
	let firstClick = $state<string | null>(null);
	let invalidStart = $state(false);
	let invalidEnd = $state(false);
	let fieldsVersion = $state(0);
	const reversed = $derived(Boolean(start && end && start > end));
	const invalid = $derived(reversed || invalidStart || invalidEnd);
	const days = $derived.by(() => {
		if (invalid || !start || !end) return null;
		const a = parseLocalDateTime(start);
		const b = parseLocalDateTime(end);
		return a && b ? dayNumber(b) - dayNumber(a) + 1 : null;
	});

	function setRange(a: string | null, b: string | null) {
		start = a;
		end = b;
		invalidStart = false;
		invalidEnd = false;
		// Also discard partially typed text when the chosen date equals the field's last valid value.
		fieldsVersion++;
	}
	function toggle(next: boolean) {
		if (next) {
			outside = false;
			draft = kind;
			setRange(committed[0] ?? null, committed[1] ?? null);
			anchor = end ?? start ?? today;
			firstClick = null;
		}
		open = next;
	}
	function choose(preset: PeriodKind) {
		firstClick = null;
		draft = preset;
		if (preset === 'custom') return;
		setRange(...periodRange(preset, today));
		calendarVersion++;
		anchor = end ?? start ?? today;
	}
	function pickDay(day: string) {
		draft = 'custom';
		if (firstClick === null) {
			firstClick = day;
			setRange(day, day);
		} else {
			const first = firstClick;
			setRange(first < day ? first : day, first < day ? day : first);
			firstClick = null;
		}
	}
	function editDate(side: 'from' | 'to', value: string | null) {
		draft = 'custom';
		firstClick = null;
		if (side === 'from') start = value;
		else end = value;
		if (value) anchor = value;
	}
	function apply() {
		if (invalid || !open) return;
		open = false;
		onchange(draft, draft === 'custom' ? start : null, draft === 'custom' ? end : null);
	}
	$effect(() => {
		if (!open) return;
		const release = untrack(() => layers.open('popup', () => (open = false)));
		const unregister = submitShortcut(apply);
		return () => {
			unregister();
			release();
		};
	});
</script>

<Popover.Root bind:open={() => open, toggle}>
	<Popover.Trigger
		bind:ref={trigger}
		class="date-range-trigger"
		aria-label={triggerName}
		title={description}
	>
		<CalendarDays size={16} aria-hidden="true" />
		<span>{triggerText}</span>
		<ChevronDown size={16} aria-hidden="true" />
	</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content
			class="date-range-popup"
			aria-label={title}
			role="dialog"
			align="start"
			sideOffset={6}
			collisionPadding={8}
			onInteractOutside={(event) => {
				outside = !(event.target instanceof Node && trigger?.contains(event.target));
			}}
			onCloseAutoFocus={(event) => {
				event.preventDefault();
				if (!outside && !open) trigger?.focus({ preventScroll: true });
			}}
		>
			<div class="body">
				<div class="presets" role="group" aria-label={t.presets}>
					<span class="presets-title">{t.presets}</span>
					<div class="choices">
						{#each REPORT_PERIODS as preset (preset)}
							<button
								type="button"
								class="preset"
								class:custom={preset === 'custom'}
								aria-pressed={draft === preset}
								onclick={() => choose(preset)}
							>
								{t[preset]}
								{#if draft === preset}<Check size={16} aria-hidden="true" />
								{:else if preset === 'custom'}<CalendarRange size={16} aria-hidden="true" />{/if}
							</button>
						{/each}
					</div>
				</div>
				<div class="calendars">
					<div class="heading">
						<h2><CalendarRange size={20} aria-hidden="true" />{title}</h2>
						<button
							class="close"
							type="button"
							aria-label={ru.common.close}
							onclick={() => (open = false)}><X size={16} aria-hidden="true" /></button
						>
					</div>
					{#key calendarVersion}
						<CalendarGrid
							{today}
							selection={{ from: start, to: end }}
							{anchor}
							label={title}
							onday={pickDay}
						/>
					{/key}
				</div>
			</div>
			<footer>
				<div class="dates">
					{#key fieldsVersion}
						<DateInput
							label={t.from}
							withCalendar={false}
							bind:value={() => start, (v) => editDate('from', v)}
							bind:invalid={invalidStart}
						/>
						<DateInput
							label={t.to}
							withCalendar={false}
							bind:value={() => end, (v) => editDate('to', v)}
							error={reversed ? t.reversed : undefined}
							bind:invalid={invalidEnd}
						/>
					{/key}
					{#if days !== null}<span class="duration num">{countLabel(days, t.dayForms)}</span>{/if}
				</div>
				<div class="actions">
					<Button onclick={() => (open = false)}>{ru.common.cancel}</Button>
					<Button variant="primary" disabled={invalid} onclick={apply}>{t.apply}</Button>
				</div>
			</footer>
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>

<style>
	:global(.date-range-trigger) {
		display: inline-flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		max-width: 100%;
		min-width: 0;
		min-height: var(--control-md);
		padding: 0 var(--space-3);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-md);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		cursor: pointer;
	}
	:global(.date-range-trigger) span {
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	:global(.date-range-trigger) :global(svg) {
		flex: none;
		color: var(--text-3);
	}
	:global(.date-range-trigger:hover) {
		background: var(--surface-3);
	}
	:global(.date-range-trigger[aria-expanded='true']) {
		border-color: var(--accent);
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	:global(.date-range-trigger[aria-expanded='true'] svg) {
		color: var(--accent-text);
	}
	:global(.date-range-trigger[aria-expanded='true'] svg:last-child) {
		transform: rotate(180deg);
	}
	:global(.date-range-popup) {
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		width: min(55rem, calc(100vw - var(--space-4)));
		max-height: min(
			calc(100dvh - var(--space-4)),
			var(--bits-popover-content-available-height, 100dvh)
		);
		overflow: auto;
		overscroll-behavior: contain;
		z-index: var(--z-popover);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-lg);
		background: var(--surface-2);
		color: var(--text);
		box-shadow: var(--shadow-lg);
		font-size: var(--text-md);
	}
	.body {
		display: grid;
		grid-template-columns: 12.5rem minmax(0, 1fr);
		min-width: 0;
	}
	.presets {
		min-width: 0;
		padding: var(--space-3);
		border-inline-end: 1px solid var(--border);
		background: var(--surface);
	}
	.presets-title {
		display: block;
		margin: var(--space-1) var(--space-2) var(--space-2);
		color: var(--text-3);
		font-size: var(--text-sm);
		font-weight: 550;
	}
	.choices {
		display: grid;
		gap: var(--space-0-5);
	}
	.preset {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		min-height: var(--control-md);
		padding: var(--space-1) var(--space-2);
		border: 0;
		border-radius: var(--radius-sm);
		background: none;
		color: var(--text-2);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.preset:hover,
	.close:hover {
		background: var(--surface-3);
		color: var(--text);
	}
	.preset[aria-pressed='true'] {
		background: var(--accent-soft);
		color: var(--accent-text);
		font-weight: 600;
	}
	.preset.custom {
		margin-top: var(--space-1);
		border-top: 1px solid var(--border);
	}
	.calendars {
		min-width: 0;
		padding: var(--space-4);
	}
	.heading {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-3);
	}
	h2 {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 650;
	}
	h2 :global(svg) {
		color: var(--accent-text);
	}
	.close {
		display: grid;
		place-items: center;
		min-width: var(--control-md);
		min-height: var(--control-md);
		border: 0;
		border-radius: var(--radius-sm);
		background: none;
		color: var(--text-3);
		cursor: pointer;
	}
	footer {
		position: sticky;
		bottom: 0;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-3);
		padding: var(--space-3) var(--space-4);
		border-top: 1px solid var(--border-strong);
		background: var(--surface-3);
	}
	.dates,
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.actions {
		margin-inline-start: auto;
	}
	.dates :global(.field) {
		display: grid;
		grid-template-columns: auto minmax(0, 7.5rem);
		align-items: center;
		column-gap: var(--space-1-5);
	}
	.dates :global(.field .error) {
		grid-column: 1 / -1;
		max-width: 17ch;
	}
	.dates :global(.mw-input) {
		text-align: center;
	}
	.duration {
		padding-inline-start: var(--space-2);
		border-inline-start: 1px solid var(--border-strong);
		color: var(--text-2);
		white-space: nowrap;
		font-size: var(--text-sm);
	}
	:global([data-width='xs']) .body,
	:global([data-width='sm']) .body {
		grid-template-columns: minmax(0, 1fr);
	}
	:global([data-width='xs']) .presets,
	:global([data-width='sm']) .presets {
		border-inline-end: 0;
		border-bottom: 1px solid var(--border);
	}
	:global([data-width='xs']) .choices,
	:global([data-width='sm']) .choices {
		display: grid;
		grid-template-rows: repeat(2, auto);
		grid-auto-flow: column;
		grid-auto-columns: max-content;
		overflow-x: auto;
	}
	:global([data-width='xs']) .preset.custom,
	:global([data-width='sm']) .preset.custom {
		margin-top: 0;
		border: 0;
	}
	:global([data-width='xs']) .calendars {
		padding: var(--space-3);
	}
	:global([data-width='xs']) footer {
		padding: var(--space-2);
	}
</style>
