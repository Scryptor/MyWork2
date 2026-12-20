<script lang="ts">
	import { Popover } from 'bits-ui';
	import { type CalendarDate, parseDate } from '@internationalized/date';
	import CalendarIcon from '@lucide/svelte/icons/calendar';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { isoDay } from '#lib/format/date.js';
	import CalendarGrid from './CalendarGrid.svelte';
	import { untrack } from 'svelte';
	import { layers } from '#lib/design/layers.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Field from './Field.svelte';
	import './popup.css';

	let {
		value = $bindable(null),
		invalid = $bindable(false),
		today,
		min,
		max,
		label,
		hint,
		help,
		error,
		required = false,
		withCalendar = true,
		disabled = false,
		id
	}: {
		value: string | null;
		/** Out: the text is not a date within min and max (the value stays); forms do not submit. */
		invalid?: boolean;
		today?: string;
		min?: string;
		max?: string;
		label?: string;
		hint?: string;
		/** «Что это?»: an icon right of the label with an explanation. */
		help?: string | readonly string[];
		error?: string;
		required?: boolean;
		/** Turn the extra calendar off when editing beside a shared calendar. */
		withCalendar?: boolean;
		disabled?: boolean;
		id?: string;
	} = $props();

	const uid = $props.id();
	const fid = $derived(id ?? uid);
	let open = $state(false);
	let openingDay = $state('');
	let trigger = $state<HTMLButtonElement | null>(null);
	let popup = $state<HTMLElement | null>(null);
	let anchorBox = $state<HTMLDivElement | null>(null);
	let outside = false;

	function toggle(next: boolean) {
		if (next) {
			openingDay = today ?? isoDay(serverClock.now());
			outside = false;
		}
		open = next;
	}
	function pickDay(iso: string) {
		show(iso);
		value = iso;
		open = false;
	}
	let text = $state('');
	let problem = $state<string | undefined>();
	let focused = false;
	/** The user typed in the field since it got focus: the text is theirs, not a copy of the value. */
	let dirty = false;
	/** The value the text stands for; any other value came from outside (another record, the calendar). */
	let synced: string | null | undefined;

	function toIso(d: CalendarDate): string {
		return d.toString();
	}
	function toDisplay(iso: string | null): string {
		if (!iso) return '';
		const [y, m, d] = iso.split('-');
		return `${d}.${m}.${y}`;
	}
	function tryIso(iso: string | undefined): CalendarDate | undefined {
		try {
			return iso ? parseDate(iso) : undefined;
		} catch {
			return undefined;
		}
	}
	/** dd.mm.yyyy (also with / or -) to a CalendarDate; undefined when not a real date. */
	function parseDisplay(s: string): CalendarDate | undefined {
		const m = /^(\d{1,2})[./-](\d{1,2})[./-](\d{4})$/.exec(s.trim());
		if (!m) return undefined;
		const iso = `${m[3]}-${m[2]!.padStart(2, '0')}-${m[1]!.padStart(2, '0')}`;
		return tryIso(iso);
	}

	function show(v: string | null) {
		synced = v;
		text = toDisplay(v);
		problem = undefined;
		if (invalid) invalid = false;
	}

	// A value from outside replaces the text, unless the field has focus: the user's own text stays until
	// they leave it, then the field shows the value (see `commit`).
	$effect.pre(() => {
		const v = value;
		untrack(() => {
			if (v !== synced && !(focused && dirty)) show(v);
		});
	});
	$effect(() => {
		if (!open) return;
		const release = untrack(() => layers.open('popup', () => (open = false)));
		// Закрываем до того, как браузер передаст фокус нажатому полю. Его обычный клик
		// и положение каретки сохраняются. Нажатиями за пределами модального окна управляет само окно.
		function pointerDown(event: PointerEvent) {
			const target = event.target;
			if (
				event.button !== 0 ||
				!(target instanceof Node) ||
				popup?.contains(target) ||
				trigger?.contains(target) ||
				!layers.takesInput(target)
			)
				return;
			outside = true;
			open = false;
		}
		document.addEventListener('pointerdown', pointerDown, true);
		return () => {
			document.removeEventListener('pointerdown', pointerDown, true);
			release();
		};
	});

	const calValue = $derived(tryIso(value ?? undefined));
	const minValue = $derived(tryIso(min));
	const maxValue = $derived(tryIso(max));

	/** The date of a text: null when empty, a problem when it is not a date within min and max. */
	function check(t: string): { date: CalendarDate | null } | { problem: string } {
		const s = t.trim();
		if (s === '') return { date: null };
		const d = parseDisplay(s);
		if (!d) return { problem: ru.fields.dateError };
		if ((minValue && d.compare(minValue) < 0) || (maxValue && d.compare(maxValue) > 0)) {
			return { problem: ru.fields.dateRangeError };
		}
		return { date: d };
	}

	function markInvalid(bad: boolean) {
		if (bad !== invalid) invalid = bad;
	}

	function accept(date: CalendarDate | null) {
		problem = undefined;
		const iso = date === null ? null : toIso(date);
		synced = iso;
		if (iso !== value) value = iso;
		markInvalid(false);
	}

	// Исправление соседней границы может сделать отвергнутый ввод допустимым.
	// Саму принятую дату не меняем, если диапазон сузился.
	$effect.pre(() => {
		void minValue;
		void maxValue;
		untrack(() => {
			if (!invalid || value !== synced) return;
			const r = check(text);
			if ('date' in r) accept(r.date);
		});
	});

	/** The value changes as the user types: a text that is a date (or empty) is written at once. */
	function input(next: string) {
		dirty = true;
		const r = check(next);
		if ('problem' in r) markInvalid(true);
		else accept(r.date);
	}

	/** On leaving the field or Enter: the error shows; a value that came from outside meanwhile wins. */
	function commit() {
		if (value !== synced) return show(value);
		const r = check(text);
		if ('problem' in r) {
			markInvalid(true);
			problem = r.problem;
			return;
		}
		accept(r.date);
		text = toDisplay(value);
	}
</script>

<Field {label} {hint} {help} error={error ?? problem} {required} id={fid}>
	{#snippet children(f)}
		<div bind:this={anchorBox} class="mw-box" class:invalid={f.invalid} class:disabled>
			<input
				class="mw-input num"
				id={f.id}
				type="text"
				inputmode="numeric"
				autocomplete="off"
				placeholder={ru.fields.datePlaceholder}
				{disabled}
				bind:value={text}
				aria-describedby={f.describedBy}
				aria-invalid={f.invalid ? 'true' : undefined}
				aria-required={required ? 'true' : undefined}
				onfocus={() => {
					focused = true;
					dirty = false;
				}}
				oninput={(e) => input(e.currentTarget.value)}
				onblur={() => {
					focused = false;
					dirty = false;
					commit();
				}}
				onkeydown={(e) => {
					if (e.key === 'Enter') commit();
				}}
			/>
			{#if withCalendar}
				<Popover.Root bind:open={() => open, toggle}>
					<Popover.Trigger
						bind:ref={trigger}
						{disabled}
						class="cal-btn"
						aria-label={ru.fields.openCalendar}
					>
						<CalendarIcon size={16} aria-hidden="true" />
					</Popover.Trigger>
					<Popover.Portal>
						<Popover.Content
							bind:ref={popup}
							class="mw-popup cal"
							customAnchor={anchorBox}
							align="start"
							sideOffset={4}
							collisionPadding={8}
							role="dialog"
							aria-label={label ?? ru.fields.openCalendar}
							onOpenAutoFocus={(event) => {
								const day = popup?.querySelector<HTMLButtonElement>(
									'button[data-bits-day][tabindex="0"]'
								);
								if (day) {
									event.preventDefault();
									day.focus({ preventScroll: true });
								}
							}}
							onInteractOutside={(event) => {
								outside = !(event.target instanceof Node && trigger?.contains(event.target));
							}}
							onCloseAutoFocus={(event) => {
								event.preventDefault();
								if (!outside && !open) trigger?.focus({ preventScroll: true });
							}}
						>
							<CalendarGrid
								today={today ?? openingDay}
								anchor={calValue?.toString() ?? today ?? openingDay}
								selection={{ day: calValue?.toString() ?? null }}
								{minValue}
								{maxValue}
								label={label ?? ru.fields.openCalendar}
								onday={pickDay}
							/>
						</Popover.Content>
					</Popover.Portal>
				</Popover.Root>
			{/if}
		</div>
	{/snippet}
</Field>

<style>
	:global(.cal-btn) {
		display: inline-flex;
		align-items: center;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-3);
		cursor: pointer;
	}
	:global(.cal-btn:hover) {
		color: var(--text);
	}
	:global(.mw-popup.cal) {
		width: min(
			calc(7 * var(--control-md) + 2 * var(--space-2) + 2px),
			calc(100vw - var(--space-4))
		);
		min-width: 0;
		max-height: min(
			calc(100dvh - var(--space-4)),
			var(--bits-popover-content-available-height, 100dvh)
		);
		padding: var(--space-2);
		overscroll-behavior: contain;
	}
	@media (pointer: coarse) {
		:global(.cal-btn) {
			justify-content: center;
			min-width: var(--control-md);
			min-height: var(--control-md);
			margin: 0 calc(-1 * var(--space-3));
		}
	}
</style>
