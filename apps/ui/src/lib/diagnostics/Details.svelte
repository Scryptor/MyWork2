<script lang="ts">
	import type { DiagnosticView } from '$api/DiagnosticView';
	import type { DiagnosticLine } from '$api/DiagnosticLine';
	import ClipboardCheck from '@lucide/svelte/icons/clipboard-check';
	import Cpu from '@lucide/svelte/icons/cpu';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
	import ListTree from '@lucide/svelte/icons/list-tree';
	import History from '@lucide/svelte/icons/history';
	import FileClock from '@lucide/svelte/icons/file-clock';
	import FileCheck from '@lucide/svelte/icons/file-check';
	import { formatPrecise } from '#lib/format/date.js';
	import { formatBytes } from '#lib/format/bytes.js';
	import { ru } from '#lib/i18n/ru.js';
	import Disclosure from '#lib/ui/Disclosure.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Slice from './Slice.svelte';
	import Rows from './Rows.svelte';
	import { destination } from './format.js';
	import { elapsed } from './chart.js';

	let { report: r }: { report: DiagnosticView } = $props();
	const t = ru.pcDiagnostics;
	const receipt = $derived(r.receipt);
	const keywords = (v: DiagnosticLine) => v.label + ' ' + v.value;
	let devicesOpen = $state(false);
	let driver = $state<number | null>(0);
	const driverGroups = $derived.by(() => {
		const missing = r.devices.filter((d) => d.problem_code === 28);
		const installed = r.devices.filter((d) => d.problem_code !== 28 && d.has_driver);
		const unknown = r.devices.filter((d) => d.problem_code !== 28 && !d.has_driver);
		return [
			{ label: 'Все устройства', items: [...missing, ...installed, ...unknown] },
			{ label: 'Нет драйвера', items: missing },
			{ label: 'Назначен драйвер', items: installed },
			{ label: 'Нет сведений', items: unknown }
		];
	});
	const filters = $derived(
		driverGroups.map((g, value) => ({ value, label: g.label + ' · ' + g.items.length }))
	);
</script>

{#snippet property(label: string, value: string, tone = 'neutral')}
	<div class="property"><span>{label}</span><b data-tone={tone}>{value || '—'}</b></div>
{/snippet}
{#snippet facts(details: DiagnosticLine[])}
	{#each details as d, i (i)}
		{@render property(d.label, d.value, d.tone)}
	{/each}
{/snippet}
<div class="sections">
	<Rows
		title="Проверки и попытки"
		icon={ClipboardCheck}
		rows={r.checks}
		search={(c) => [c.title, c.location, c.status, c.note, ...c.details.map(keywords)].join(' ')}
	>
		{#snippet children(c)}
			<div class="heading">
				<strong
					>{c.title}{c.device_number ? ' · №' + c.device_number : ''}{c.location
						? ' · ' + c.location
						: ''}</strong
				>
				<b data-tone={c.tone}>{c.status}</b>
			</div>
			<div class="meta">Попытка {c.attempt} · {c.method} · {elapsed(c.at_ms)}</div>
			{#if c.confirmed}<span class="flag">Последний подтверждённый результат</span>{/if}
			{#if c.latest && !c.confirmed}<span class="flag">Последняя попытка</span>{/if}
			{@render facts(c.details)}
			{#if c.note}<div class="note">{c.note}</div>{/if}
		{/snippet}
	</Rows>
	{#if r.devices.length}
		<Disclosure
			title={t.drivers}
			icon={Cpu}
			inset
			meta={String(r.devices.length)}
			bind:expanded={devicesOpen}
		>
			{#if devicesOpen}
				<Select
					items={filters}
					label="Драйверы"
					bind:value={() => driver ?? 0, (v) => (driver = v)}
				/>
				{#key driver}
					<Slice
						rows={driverGroups[driver ?? 0]!.items}
						search={(d) =>
							[d.number, d.name, d.status, d.problem_code, ...d.details.map(keywords)].join(' ')}
					>
						{#snippet children(d)}
							<div class="heading">
								<strong>№{d.number} · {d.name}</strong><b data-tone={d.tone}>{d.status}</b>
							</div>
							{@render facts(d.details)}
						{/snippet}
					</Slice>
				{/key}
			{/if}
		</Disclosure>
	{/if}
	<Rows title="Состав проверки" icon={ListChecks} rows={r.groups} search={keywords}>
		{#snippet children(line)}{@render property(line.label, line.value, line.tone)}{/snippet}
	</Rows>
	<Rows title="Параметры прогона" icon={SlidersHorizontal} rows={r.profile} search={keywords}>
		{#snippet children(line)}{@render property(line.label, line.value, line.tone)}{/snippet}
	</Rows>
	<Rows
		title="События осмотра"
		icon={FileClock}
		rows={r.events}
		search={(e) => e.label + ' ' + e.details}
	>
		{#snippet children(e)}
			<div class="heading">
				<strong>{e.label}</strong><span class="meta num">{elapsed(e.at_ms)}</span>
			</div>
			{#if e.details}<div class="note">{e.details}</div>{/if}
		{/snippet}
	</Rows>
	<Rows
		title="События Windows"
		icon={History}
		rows={r.history}
		search={(e) => e.label + ' ' + e.code}
	>
		{#snippet children(e)}
			<div class="heading">
				<strong>{e.label} · код {e.code}</strong><span>Событий {e.count}</span>
			</div>
			<div class="meta">
				{e.prior ? 'До осмотра' : 'За время осмотра'} · последнее {formatPrecise(e.last_at)}
			</div>
		{/snippet}
	</Rows>
	<Rows
		title="Исходные значения"
		icon={ListTree}
		rows={r.properties}
		search={(p) => [p.device_number, p.source, p.label, p.value].join(' ')}
	>
		{#snippet children(p)}
			{@render property(p.label, p.value, p.missing ? 'muted' : 'neutral')}
			<span class="meta">{p.device_number ? '№' + p.device_number + ' · ' : ''}{p.source}</span>
		{/snippet}
	</Rows>
	<Disclosure title="Сведения о файле" icon={FileCheck} inset meta={formatBytes(receipt.size)}>
		{@render property('Начало осмотра', formatPrecise(r.started_at))}
		{@render property('Отчёт', receipt.report_id)}
		{@render property('Версия программы', receipt.summary?.app_version ?? '—')}
		{@render property('В файле', destination(receipt.summary?.order ?? null))}
		{@render property('При отправке', destination(receipt.target))}
		{@render property(
			receipt.source === 'file' ? t.file : t.lan,
			formatPrecise(receipt.received_at)
		)}
		{@render property('SHA-256', receipt.sha256)}
	</Disclosure>
</div>

<style>
	.heading {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-1) var(--space-2);
	}
	.property {
		display: grid;
		grid-template-columns: minmax(0, 2fr) minmax(0, 3fr);
		gap: var(--space-2);
		margin-top: var(--space-1);
		align-items: baseline;
	}
	.property span,
	.meta,
	.flag {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	b {
		font-weight: 500;
		white-space: pre-wrap;
	}
	.note {
		white-space: pre-wrap;
		margin-top: var(--space-1);
	}
	.flag {
		display: inline-block;
		font-weight: 600;
	}
	:global([data-width='xs']) .property {
		grid-template-columns: minmax(0, 1fr);
		gap: 0;
	}
</style>
