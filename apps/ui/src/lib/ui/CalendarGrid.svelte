<script lang="ts">
	import { endOfWeek, parseDate, startOfWeek, type DateValue } from '@internationalized/date';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import { Calendar } from 'bits-ui';
	import { tick } from 'svelte';
	import { display } from '#lib/design/prefs.svelte.js';
	import { formatDateRange } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';

	let {
		today,
		selection,
		anchor,
		minValue,
		maxValue,
		label,
		onday
	}: {
		today: string;
		selection: { day: string | null } | { from: string | null; to: string | null };
		/** Последний видимый месяц при открытии или внешней смене даты. */
		anchor: string;
		minValue?: DateValue;
		maxValue?: DateValue;
		label: string;
		onday: (day: string) => void;
	} = $props();

	let calendar = $state<HTMLElement | null>(null);
	const single = $derived('day' in selection);
	const from = $derived('day' in selection ? selection.day : selection.from);
	const to = $derived('day' in selection ? selection.day : selection.to);
	const numberOfMonths = $derived(single || display.phone ? 1 : 2);
	const monthFormat = new Intl.DateTimeFormat('ru-RU', { month: 'long', timeZone: 'UTC' });

	function constrain(date: DateValue): DateValue {
		if (minValue && date.compare(minValue) < 0) return minValue;
		if (maxValue && date.compare(maxValue) > 0) return maxValue;
		return date;
	}
	let placeholder: DateValue = $derived(
		constrain(parseDate(anchor)).subtract({ months: numberOfMonths - 1 })
	);

	function monthName(date: DateValue): string {
		const name = monthFormat.format(date.toDate('UTC'));
		return name.charAt(0).toUpperCase() + name.slice(1);
	}

	/** Стрелки обрабатывает Calendar. Для более дальнего перехода сначала открываем нужный месяц. */
	async function jump(event: KeyboardEvent, date: DateValue) {
		if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
		let target: DateValue;
		switch (event.key) {
			case 'Home':
				target = startOfWeek(date, 'ru-RU', 'mon');
				break;
			case 'End':
				target = endOfWeek(date, 'ru-RU', 'mon');
				break;
			case 'PageUp':
				target = date.subtract({ months: 1 });
				break;
			case 'PageDown':
				target = date.add({ months: 1 });
				break;
			default:
				return;
		}
		event.preventDefault();
		target = constrain(target);
		placeholder = target;
		await tick();
		calendar?.querySelector<HTMLButtonElement>(`button[data-value="${target}"]`)?.focus();
	}

	function inRange(day: string): boolean {
		return day === from || day === to || (from !== null && to !== null && day > from && day < to);
	}
</script>

{#key `${anchor}/${numberOfMonths}`}
	<Calendar.Root
		type="single"
		locale="ru-RU"
		weekStartsOn={1}
		weekdayFormat="short"
		calendarLabel={label}
		{minValue}
		{maxValue}
		{numberOfMonths}
		bind:ref={calendar}
		bind:placeholder
		preventDeselect
		onValueChange={(date) => {
			if (date) onday(date.toString());
		}}
	>
		{#snippet children({ months, weekdays })}
			<div class="months" class:single>
				<!-- При перелистывании остаются те же кнопки заголовка и фокус на нажатой стрелке. -->
				{#each months as month, i (i)}
					{@const name = monthName(month.value)}
					<div class="month">
						<div class="month-header">
							{#if i === 0}
								<Calendar.PrevButton>
									{#snippet child({ props })}
										<button
											{...props}
											disabled={false}
											tabindex={props.disabled ? -1 : undefined}
											class="prev"
											aria-label={ru.fields.prevMonth}
										>
											<ChevronLeft aria-hidden="true" />
										</button>
									{/snippet}
								</Calendar.PrevButton>
							{/if}
							<h3>{name} <span>{month.value.year}</span></h3>
							{#if i === months.length - 1}
								<Calendar.NextButton>
									{#snippet child({ props })}
										<button
											{...props}
											disabled={false}
											tabindex={props.disabled ? -1 : undefined}
											class="next"
											aria-label={ru.fields.nextMonth}
										>
											<ChevronRight aria-hidden="true" />
										</button>
									{/snippet}
								</Calendar.NextButton>
							{/if}
						</div>
						<Calendar.Grid
							class="range-grid"
							aria-label="{name} {month.value.year}"
							aria-multiselectable={single ? undefined : true}
						>
							<Calendar.GridHead>
								<Calendar.GridRow>
									{#each weekdays as weekday (weekday)}
										<Calendar.HeadCell class="range-weekday">{weekday}</Calendar.HeadCell>
									{/each}
								</Calendar.GridRow>
							</Calendar.GridHead>
							<Calendar.GridBody>
								{#each month.weeks as week, w (w)}
									<Calendar.GridRow>
										{#each week as date (date.toString())}
											{#if date.month === month.value.month}
												{@const iso = date.toString()}
												{@const selected = inRange(iso)}
												<Calendar.Cell {date} month={month.value}>
													{#snippet child({ props })}
														<td {...props} class="range-cell" aria-selected={selected}>
															<Calendar.Day>
																{#snippet child({ props: dayProps, disabled })}
																	<button
																		{...dayProps}
																		{disabled}
																		type="button"
																		class="day"
																		onfocus={() => (placeholder = date)}
																		onkeydown={(event) => void jump(event, date)}
																		class:selected
																		class:bound={iso === from || iso === to}
																		class:start={iso === from || date.day === 1}
																		class:end={iso === to ||
																			date.day === date.calendar.getDaysInMonth(date)}
																		aria-label="{formatDateRange(iso, iso)} г."
																		aria-current={iso === today ? 'date' : undefined}
																		>{date.day}</button
																	>
																{/snippet}
															</Calendar.Day>
														</td>
													{/snippet}
												</Calendar.Cell>
											{:else}
												<td class="range-cell" aria-hidden="true"></td>
											{/if}
										{/each}
									</Calendar.GridRow>
								{/each}
							</Calendar.GridBody>
						</Calendar.Grid>
					</div>
				{/each}
			</div>
		{/snippet}
	</Calendar.Root>
{/key}

<style>
	.months {
		display: flex;
		min-width: 0;
	}
	.month {
		flex: 1 1 0;
		min-width: 0;
	}
	.month + .month {
		border-inline-start: 1px solid var(--border);
		padding-inline-start: var(--space-3);
		margin-inline-start: var(--space-3);
	}
	.month-header {
		display: grid;
		grid-template-columns: var(--control-md) 1fr var(--control-md);
		align-items: center;
	}
	h3 {
		grid-column: 2;
		grid-row: 1;
		text-align: center;
		font-size: var(--text-lg);
		margin: 0;
	}
	h3 span {
		color: var(--text-2);
		font-weight: 500;
	}
	.prev,
	.next {
		display: grid;
		place-items: center;
		grid-row: 1;
		height: var(--control-md);
		padding: 0;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-sm);
		background: var(--surface-3);
		color: var(--text-2);
		cursor: pointer;
	}
	.prev {
		grid-column: 1;
	}
	.next {
		grid-column: 3;
	}
	.prev:hover,
	.next:hover,
	.day:hover {
		background: var(--surface-3);
		color: var(--text);
	}
	:global(.range-grid) {
		border-collapse: separate;
		border-spacing: 0 var(--space-0-5);
		table-layout: fixed;
		width: 100%;
	}
	:global(.range-weekday) {
		height: var(--control-md);
		font-size: var(--text-sm);
		text-transform: capitalize;
		color: var(--text-3);
		font-weight: 500;
	}
	.range-cell {
		padding: 0;
	}
	.day {
		display: block;
		width: 100%;
		min-height: var(--control-lg);
		padding: 0;
		border: 0;
		border-radius: var(--radius-sm);
		background: transparent;
		color: var(--text);
		font: inherit;
		font-variant-numeric: tabular-nums;
		cursor: pointer;
	}
	.single :global(.range-weekday) {
		height: calc(var(--text-sm) * var(--leading-normal) + var(--space-1));
	}
	.single .day {
		min-height: var(--control-md);
	}
	.day:disabled,
	.prev[aria-disabled='true'],
	.next[aria-disabled='true'] {
		color: var(--text-disabled);
		background: transparent;
		cursor: not-allowed;
	}

	.selected,
	.selected:hover {
		border-radius: 0;
		background: var(--accent-soft);
		color: var(--accent-text);
		font-weight: 600;
	}
	.range-cell:first-child .selected,
	.selected.start {
		border-start-start-radius: var(--radius-sm);
		border-end-start-radius: var(--radius-sm);
	}
	.range-cell:last-child .selected,
	.selected.end {
		border-start-end-radius: var(--radius-sm);
		border-end-end-radius: var(--radius-sm);
	}
	.bound,
	.bound:hover {
		background: var(--accent);
		color: var(--on-accent);
		border-radius: var(--radius-sm);
	}
	.day[aria-current='date']:not(.selected) {
		box-shadow: inset 0 0 0 1px var(--accent);
	}
	.day:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
</style>
