<script lang="ts">
	import RollPicker from './RollPicker.svelte';
	import Refresh from '@lucide/svelte/icons/refresh-cw';
	import type { LabelProfile } from '$api/LabelProfile';
	import Select from '#lib/ui/Select.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import { type Station, nameOf, printerStatus, sameRoll } from './printers.svelte.js';
	import { rollDetails, rollTitle } from './rolls.js';
	let {
		station,
		profiles,
		onchange,
		onsetup,
		allowOffline = true
	}: {
		station: Station;
		profiles: LabelProfile[];
		onchange?: (p: LabelProfile) => void;
		onsetup?: () => void;
		allowOffline?: boolean;
	} = $props();
	const printer = $derived(station.selected);
	const missing = $derived(station.loaded && station.id > 0 && !printer);
	const choices = $derived([
		...(allowOffline ? [{ value: 0, label: 'Только предпросмотр' }] : []),
		...station.list.available.map((p) => ({ value: p.id, label: nameOf(p) })),
		...(missing ? [{ value: station.id, label: 'Принтер недоступен', disabled: true }] : [])
	]);
	const papers = $derived(
		profiles.some((p) => sameRoll(p, station.paper)) ? profiles : [station.paper, ...profiles]
	);
	function choose(id: number | null) {
		if (id === null) return;
		station.choose(id);
		onchange?.(station.paper);
	}
</script>

<div class="target">
	<div class="select">
		<Select
			label="Термопринтер"
			items={choices}
			disabled={!choices.length}
			placeholder="Выберите принтер"
			bind:value={() => station.id || (allowOffline ? 0 : null), choose}
		/>
	</div>
	{#if printer}
		<div class="state" class:warn={!station.ready || printer.status !== 'Готов'}>
			<span>{rollDetails(printer.profile, printer.system)}</span>
			<strong>{printerStatus(printer)}</strong>
		</div>
	{:else}
		<div class="select">
			<Select
				label="Рулон для макета"
				items={papers.map((p, value) => ({
					value,
					label: rollTitle(p)
				}))}
				bind:value={
					() => papers.findIndex((p) => sameRoll(p, station.paper)),
					(i) => {
						if (i !== null) {
							station.usePaper(papers[i]!);
							onchange?.(station.paper);
						}
					}
				}
			/>
		</div>
	{/if}
	{#if allowOffline}
		<RollPicker
			compact
			initial={station.paper}
			onpick={(p) => {
				station.previewRoll(p);
				onchange?.(p);
			}}
		/>
	{/if}
	<Button
		variant="ghost"
		icon={Refresh}
		onclick={() => void station.refresh()}
		aria-label="Обновить принтеры"
		title="Обновить принтеры"
	/>
</div>
{#if station.error}<Callout tone="warning">{station.error}</Callout>
{:else if missing}<Callout tone="warning"
		>Выбранный принтер недоступен. Проверьте общий доступ или выберите устройство.</Callout
	>
{:else if printer && station.stale}
	<Callout tone="warning">
		{#if rollDetails(station.paper, printer.system) !== rollDetails(printer.profile, printer.system)}
			Рулон изменён. Было {rollDetails(station.paper, printer.system)}, теперь {rollDetails(
				printer.profile,
				printer.system
			)}.
		{:else}Параметры принтера изменились. Проверьте макет ещё раз.{/if}
		<Button
			size="sm"
			onclick={() => {
				station.acceptRoll();
				onchange?.(station.paper);
			}}>Подогнать копию</Button
		>
	</Callout>
{:else if station.loaded && !station.list.available.length}
	<div class="lbl-row lbl-muted">
		<span
			>Для печати попросите ответственного подключить термопринтер в настольном MyWork и открыть к
			нему доступ.</span
		>
		{#if onsetup}<Button size="sm" onclick={onsetup}>К принтерам</Button>{/if}
	</div>
{/if}

<style>
	.target {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: var(--space-2);
		min-width: 0;
	}
	.select {
		flex: 1 1 12rem;
		min-width: 0;
	}
	.state {
		display: grid;
		gap: var(--space-1);
		font-size: var(--text-sm);
		padding-inline: var(--space-2);
	}
	.state strong {
		font-weight: 600;
		color: var(--success-text);
	}
	.warn strong {
		color: var(--warning-text);
	}
	:global([data-width='xs']) .select:first-child {
		flex-basis: 100%;
	}
</style>
