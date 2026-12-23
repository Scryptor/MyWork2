<script lang="ts">
	import type { DiagnosticComparison } from '$api/DiagnosticComparison';
	import type { DiagnosticChange } from '$api/DiagnosticChange';
	import ClipboardCheck from '@lucide/svelte/icons/clipboard-check';
	import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
	import Cpu from '@lucide/svelte/icons/cpu';
	import HardDrive from '@lucide/svelte/icons/hard-drive';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { ru } from '#lib/i18n/ru.js';
	import Rows from './Rows.svelte';
	import Measurements from './Measurements.svelte';
	import { reportTitle } from './format.js';

	let { comparison: c }: { comparison: DiagnosticComparison } = $props();
	let confirmed = $state(false);
	const t = ru.pcDiagnostics;
	const tables = $derived([
		{ title: 'Условия и параметры', icon: SlidersHorizontal, rows: c.conditions },
		{ title: 'Изменения в проверках', icon: ClipboardCheck, rows: c.checks },
		{ title: 'Изменения устройств и драйверов', icon: Cpu, rows: c.devices },
		{ title: 'Накопители и SMART', icon: HardDrive, rows: c.smart }
	]);
	const keywords = (r: DiagnosticChange) => [r.title, r.before, r.after, r.note].join(' ');
</script>

<section class="comparison" aria-label="Сравнение отчётов">
	<h3>
		{c.before.summary?.stage === 'before' && c.after.summary?.stage === 'after'
			? 'До и после ремонта'
			: 'Сравнение отчётов'}
	</h3>
	<div class="pair">
		<span><b>{t.before}</b> · {reportTitle(c.before)}</span>
		<span><b>{t.after}</b> · {reportTitle(c.after)}</span>
	</div>
	{#if c.before.summary?.demo && !c.after.summary?.demo}
		<Callout tone="warning">Исходный отчёт содержит демонстрационные данные.</Callout>
	{/if}
	{#if c.before.summary?.protected}
		<Callout tone="warning">В исходном отчёте сработала защита.</Callout>
	{/if}
	{#if c.issues.length}
		<Callout tone="warning" title="Учитывайте различия между отчётами">
			{#each c.issues as issue, i (i)}<div>{issue}</div>{/each}
		</Callout>
	{/if}
	{#if c.needs_confirmation}
		<Checkbox label="Показать сравнение с учётом расхождений" bind:checked={confirmed} />
	{/if}
	{#if confirmed || !c.needs_confirmation}
		<Measurements metrics={c.metrics} beforeId={c.before.id} afterId={c.after.id} />
		<div class="sections">
			{#each tables as table (table.title)}
				<Rows {...table} search={keywords}>
					{#snippet children(row)}
						<strong>{row.title}</strong>
						<div class="values">
							<span><small>{t.before}</small>{row.before || '—'}</span>
							<span><small>{t.after}</small>{row.after || '—'}</span>
						</div>
						{#if row.note}<span data-tone={row.tone}>{row.note}</span>{/if}
					{/snippet}
				</Rows>
			{/each}
		</div>
	{/if}
</section>

<style>
	.comparison {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
	}
	h3 {
		margin: 0;
		font-size: var(--text-xl);
	}
	.pair {
		display: grid;
		gap: var(--space-1);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.values {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-3);
		padding-block: var(--space-1);
	}
	small {
		display: block;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
</style>
