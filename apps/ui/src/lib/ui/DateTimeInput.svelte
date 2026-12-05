<script lang="ts">
	import { untrack } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import DateInput from './DateInput.svelte';
	import TextInput from './TextInput.svelte';

	let {
		label,
		value = $bindable(null),
		invalid = $bindable(false),
		today
	}: {
		label: string;
		/** Местные дата и время с точностью до минуты, например 2026-12-05T15:00. */
		value: string | null;
		/** Пока заполнена только часть срока или ввод ошибочен, value равен null. */
		invalid?: boolean;
		today?: string;
	} = $props();

	let day = $state<string | null>(null);
	let invalidDay = $state(false);
	let time = $state('');
	let timeVisited = $state(false);
	let synced: string | null | undefined;
	let revision = $state(0);

	function readTime(text: string): string | null {
		const withColon = text.replace(/^(\d{2})(\d{2})$/, '$1:$2');
		const match = /^(\d{1,2}):(\d{2})$/.exec(withColon);
		if (!match || Number(match[1]) > 23 || Number(match[2]) > 59) return null;
		return match[1]!.padStart(2, '0') + ':' + match[2];
	}

	const timeError = $derived(
		timeVisited && (day || time) && !readTime(time) ? ru.fields.timeError : undefined
	);

	// Правка одной части сохраняет черновик второй. Внешнее значение заменяет обе части.
	$effect.pre(() => {
		const next = value;
		untrack(() => {
			if (next === synced) return;
			synced = next;
			if (invalidDay) revision++;
			day = next?.slice(0, 10) ?? null;
			time = next?.slice(11, 16) ?? '';
			invalidDay = false;
			timeVisited = false;
			invalid = false;
		});
	});

	function publish() {
		const clock = readTime(time);
		const complete = !invalidDay && day && clock ? day + 'T' + clock : null;
		invalid = invalidDay || (complete === null && (day !== null || time !== ''));
		synced = complete;
		value = complete;
	}

	function finishTime() {
		timeVisited = true;
		time = readTime(time) ?? time;
	}
</script>

<div class="date-time" role="group" aria-label={label}>
	{#key revision}
		<DateInput
			{label}
			{today}
			bind:value={
				() => day,
				(v) => {
					day = v;
					publish();
				}
			}
			bind:invalid={
				() => invalidDay,
				(v) => {
					invalidDay = v;
					publish();
				}
			}
		/>
	{/key}
	<TextInput
		label={ru.fields.time}
		placeholder={ru.fields.timePlaceholder}
		inputmode="numeric"
		autocomplete="off"
		bind:value={
			() => time,
			(v) => {
				time = v;
				timeVisited = false;
				publish();
			}
		}
		onblur={finishTime}
		onenter={finishTime}
		error={timeError}
	/>
</div>

<style>
	.date-time {
		display: grid;
		grid-template-columns: minmax(0, 1fr) calc(var(--space-4) * 5);
		gap: var(--space-2);
		width: min(100%, calc(var(--space-4) * 18));
		min-width: 0;
		align-items: start;
	}
</style>
