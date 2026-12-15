<script lang="ts">
	import { parseDate } from '@internationalized/date';
	import Calendar from '@lucide/svelte/icons/calendar';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import { tick } from 'svelte';
	import { serverClock } from '#lib/api/server-clock.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import {
		formatDate,
		formatTime,
		isoDay,
		parseLocalDateTime,
		replaceDay
	} from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import CalendarGrid from './CalendarGrid.svelte';

	let {
		label,
		value = $bindable(),
		invalid = $bindable(false),
		timeOnly = false,
		disabled = false
	}: {
		label: string;
		/** Местная дата и время мастерской до секунды. */
		value: string;
		/** Пока время не заполнено или ещё не наступило, форма не должна сохранять значение. */
		invalid?: boolean;
		/** День уже выбирается отдельным календарём, который допускает очистку даты. */
		timeOnly?: boolean;
		disabled?: boolean;
	} = $props();

	const t = ru.orderDateTime;
	const uid = $props.id();
	const units = ['hour', 'minute'] as const;
	type Unit = (typeof units)[number];
	const limit = { hour: 24, minute: 60 };
	const two = (n: number) => String(n).padStart(2, '0');
	const options = {
		hour: Array.from({ length: 24 }, (_, i) => two(i)),
		minute: Array.from({ length: 12 }, (_, i) => two(i * 5))
	};
	let panel = $state<Unit | 'calendar' | null>(null);
	let trigger = $state<HTMLButtonElement>();
	let choices = $state<HTMLDivElement>();
	const inputs = $state<Partial<Record<Unit, HTMLInputElement>>>({});

	// В открытом редакторе меняется граница допустимого времени, но выбранный день остаётся.
	let now = $state.raw(serverClock.now());
	$effect(() => {
		let timer: ReturnType<typeof setTimeout>;
		function refresh() {
			clearTimeout(timer);
			const instant = serverClock.now();
			now = instant;
			timer = setTimeout(refresh, (60 - instant.second) * 1000);
		}
		refresh();
		document.addEventListener('visibilitychange', refresh);
		return () => {
			clearTimeout(timer);
			document.removeEventListener('visibilitychange', refresh);
		};
	});
	const today = $derived(isoDay(now));
	const yesterday = $derived(parseDate(today).subtract({ days: 1 }).toString());

	let day = $state('');
	let text = $state({ hour: '', minute: '' });
	let original = '';
	let synced: string | undefined;
	$effect.pre(() => {
		if (value === synced) return;
		original = synced = value;
		const date = parseLocalDateTime(value);
		day = date ? isoDay(date) : today;
		text = date ? { hour: two(date.hour), minute: two(date.minute) } : { hour: '', minute: '' };
		panel = null;
	});

	const valid = (unit: Unit) => text[unit] !== '' && Number(text[unit]) < limit[unit];
	const time = $derived(
		valid('hour') && valid('minute') ? two(Number(text.hour)) + ':' + two(Number(text.minute)) : ''
	);
	const future = $derived(day > today || (day === today && time > formatTime(now)));
	const error = $derived(!time ? ru.fields.timeError : future ? t.future : '');
	$effect.pre(() => {
		invalid = !!error;
	});

	function publish() {
		if (!time) return;
		// Восстанавливаем секунды и при возврате к исходной минуте после нескольких нажатий.
		const initial = parseLocalDateTime(original);
		value = synced =
			initial && formatTime(initial) === time ? replaceDay(original, day) : `${day}T${time}:00`;
	}

	function pickDay(next: string) {
		day = next;
		publish();
		if (panel === 'calendar') trigger?.focus({ preventScroll: true });
		panel = null;
	}

	async function toggleCalendar() {
		panel = panel === 'calendar' ? null : 'calendar';
		await tick();
		choices?.querySelector<HTMLButtonElement>('button[data-bits-day][tabindex="0"]')?.focus();
	}

	async function openGrid(unit: Unit) {
		panel = unit;
		await tick();
		(
			choices?.querySelector<HTMLButtonElement>('button[aria-pressed="true"]') ??
			choices?.querySelector('button')
		)?.focus();
	}

	function pick(unit: Unit, next: string) {
		text[unit] = next;
		publish();
		if (unit === 'hour') void openGrid('minute');
		else {
			panel = null;
			inputs.minute?.focus({ preventScroll: true });
		}
	}

	function step(unit: Unit, delta: number) {
		const size = limit[unit];
		text[unit] = two((Number(text[unit]) + delta + size) % size);
		panel = null;
		publish();
	}

	function toMinutes() {
		panel = 'minute';
		inputs.minute?.focus({ preventScroll: true });
	}

	function typeDigits(unit: Unit, el: HTMLInputElement) {
		text[unit] = el.value = el.value.replace(/\D/g, '').slice(0, 2);
		publish();
		if (valid(unit) && text[unit].length === 2) {
			if (unit === 'hour') toMinutes();
			else panel = null;
		} else panel = unit;
	}

	function fieldKey(e: KeyboardEvent, unit: Unit) {
		if (e.altKey && e.key === 'ArrowDown') {
			e.preventDefault();
			void openGrid(unit);
		} else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
			e.preventDefault();
			step(unit, e.key === 'ArrowUp' ? 1 : -1);
			inputs[unit]?.select();
		} else if (unit === 'hour' && e.key === ':') {
			e.preventDefault();
			toMinutes();
		}
	}

	const columns = $derived(display.phone ? 4 : 6);
	function gridKey(e: KeyboardEvent, index: number) {
		const offsets: Record<string, number> = {
			ArrowUp: -columns,
			ArrowDown: columns,
			ArrowLeft: -1,
			ArrowRight: 1
		};
		const offset = offsets[e.key];
		if (offset === undefined) return;
		e.preventDefault();
		choices?.querySelectorAll('button')[index + offset]?.focus();
	}

	function closeGrid(e: KeyboardEvent) {
		if (e.key !== 'Escape' || !panel || e.isComposing) return;
		e.preventDefault();
		e.stopPropagation();
		(panel === 'calendar' ? trigger : inputs[panel])?.focus({ preventScroll: true });
		panel = null;
	}
</script>

<div class="picker num" role="group" aria-label={label} onkeydowncapture={closeGrid}>
	<div class="line">
		{#if !timeOnly}
			<div class="date">
				<div class="caption">{label}</div>
				<div class="days">
					<button
						type="button"
						aria-pressed={day === today}
						{disabled}
						onclick={() => pickDay(today)}>{ru.period.today}</button
					>
					<button
						type="button"
						aria-pressed={day === yesterday}
						{disabled}
						onclick={() => pickDay(yesterday)}>{ru.period.yesterday}</button
					>
					<button
						bind:this={trigger}
						type="button"
						aria-label={t.calendar(formatDate(day))}
						aria-expanded={panel === 'calendar'}
						aria-controls={panel === 'calendar' ? uid : undefined}
						{disabled}
						onclick={toggleCalendar}
					>
						<Calendar size={16} aria-hidden="true" />{formatDate(day)}
					</button>
				</div>
			</div>
		{/if}
		<div class="clock">
			<div class="caption">{t.time(label)}</div>
			<div class="time">
				{#each units as unit (unit)}
					{#if unit === 'minute'}<span aria-hidden="true">:</span>{/if}
					<div class="unit">
						<input
							type="text"
							bind:this={inputs[unit]}
							class:active={panel === unit}
							aria-label={t[unit]}
							aria-invalid={!valid(unit) || future}
							aria-describedby={error ? uid + '-error' : undefined}
							aria-controls={panel === unit ? uid : undefined}
							aria-keyshortcuts="Alt+ArrowDown"
							inputmode="numeric"
							maxlength="2"
							autocomplete="off"
							{disabled}
							value={text[unit]}
							oninput={(e) => typeDigits(unit, e.currentTarget)}
							onfocus={(e) => e.currentTarget.select()}
							onclick={(e) => {
								e.currentTarget.select();
								panel = panel === unit ? null : unit;
							}}
							onblur={() => {
								if (text[unit].length === 1) text[unit] = two(Number(text[unit]));
							}}
							onkeydown={(e) => fieldKey(e, unit)}
						/>
						<button
							type="button"
							tabindex="-1"
							aria-label={t.increase(t[unit])}
							{disabled}
							onclick={() => step(unit, 1)}
						>
							<ChevronUp size={16} aria-hidden="true" />
						</button>
						<button
							type="button"
							tabindex="-1"
							aria-label={t.decrease(t[unit])}
							{disabled}
							onclick={() => step(unit, -1)}
						>
							<ChevronDown size={16} aria-hidden="true" />
						</button>
					</div>
				{/each}
			</div>
		</div>
	</div>
	{#if panel && !disabled}
		<div class="options" class:end={panel !== 'calendar'} bind:this={choices} id={uid}>
			{#if panel === 'calendar'}
				<CalendarGrid
					{label}
					{today}
					selection={{ day }}
					anchor={day}
					maxValue={parseDate(today)}
					onday={pickDay}
				/>
			{:else}
				{@const unit = panel}
				<div class="caption">{t[unit]}</div>
				<div class="grid" style:--columns={columns}>
					{#each options[unit] as option, i (option)}
						<button
							type="button"
							aria-pressed={valid(unit) && Number(text[unit]) === Number(option)}
							aria-label="{t[unit]} {option}"
							onclick={() => pick(unit, option)}
							onkeydown={(e) => gridKey(e, i)}>{option}</button
						>
					{/each}
				</div>
			{/if}
		</div>
	{/if}
	{#if error}<div class="error" role="alert" id={uid + '-error'}>{error}</div>{/if}
</div>

<style>
	.picker {
		--field-height: calc(var(--control-lg) + var(--space-2));
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		min-width: 0;
		color: var(--text);
		font-size: var(--text-md);
	}
	.line,
	.days,
	.time {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.line {
		gap: var(--space-3) var(--space-6);
	}
	.date {
		flex: 1 1 calc(12 * var(--space-6));
		min-width: 0;
	}
	.clock {
		flex: 1 1 calc(11 * var(--space-4));
		min-width: 0;
	}
	.caption {
		margin-bottom: var(--space-1-5);
		color: var(--text-2);
	}
	button,
	input {
		box-sizing: border-box;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-md);
		background: var(--surface);
		color: inherit;
		font: inherit;
		font-variant-numeric: tabular-nums;
	}
	button {
		display: inline-flex;
		justify-content: center;
		align-items: center;
		gap: var(--space-1-5);
		padding: 0 var(--space-2);
		background: var(--surface-2);
		cursor: pointer;
	}
	.days button {
		flex: auto;
		min-height: var(--field-height);
	}
	.days button:last-child {
		background: transparent;
	}
	.days button[aria-pressed='true'],
	.days button[aria-expanded='true'],
	input.active {
		border-color: var(--accent);
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.time {
		flex-wrap: nowrap;
		align-items: center;
		gap: var(--space-1-5);
		font-size: var(--text-xl);
	}
	.unit {
		display: grid;
		grid-template-columns: minmax(0, 1fr) var(--row-height);
		grid-template-rows: repeat(2, calc(var(--field-height) / 2));
		flex: 1;
	}
	input {
		grid-row: span 2;
		padding: 0 var(--space-1);
		width: 100%;
		border-radius: var(--radius-md) 0 0 var(--radius-md);
		font-size: var(--text-2xl);
		font-weight: 550;
		text-align: center;
	}
	input[aria-invalid='true'] {
		border-color: var(--danger);
	}
	.unit button {
		padding: 0;
		border-left: none;
		border-radius: 0 var(--radius-md) 0 0;
	}
	.unit button + button {
		border-top: none;
		border-radius: 0 0 var(--radius-md) 0;
	}
	.options {
		box-sizing: border-box;
		width: min(100%, calc(23 * var(--space-4)));
		padding: var(--space-2);
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.end {
		justify-self: end;
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(var(--columns), minmax(0, 1fr));
		gap: var(--space-0-5);
	}
	.grid button {
		min-height: var(--control-lg);
		padding: 0;
		border-color: transparent;
	}
	.grid button[aria-pressed='true'] {
		background: var(--accent);
		color: var(--on-accent);
		font-weight: 600;
	}
	button:enabled:hover {
		border-color: var(--accent);
	}
	.unit button:hover:enabled {
		color: var(--accent-text);
	}
	button:disabled,
	input:disabled {
		color: var(--text-disabled);
		cursor: not-allowed;
	}
	.error {
		color: var(--danger-text);
	}
	@media (pointer: coarse) {
		.picker {
			--field-height: var(--control-lg);
		}
		.unit {
			grid-template-columns: minmax(0, 1fr) var(--control-lg);
			grid-template-rows: repeat(2, var(--control-lg));
		}
	}
</style>
