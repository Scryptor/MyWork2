<script lang="ts">
	import type { LabelPrinter } from '$api/LabelPrinter';
	import { untrack } from 'svelte';
	import Refresh from '@lucide/svelte/icons/refresh-cw';
	import { app } from '#lib/app/context.svelte.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import { availablePrinters, nameOf, printerStatus, failure } from './printers.svelte.js';
	import { rollDetails } from './rolls.js';
	import {
		preferredThermal,
		accountForLabels,
		readyForAutomatic,
		rememberRoute,
		canUseThermal
	} from './routing.svelte.js';

	const plan = $derived(preferredThermal());
	const enabled = $derived(canUseThermal() && !!app.labelScope);
	let printers = $state.raw<LabelPrinter[]>([]);
	let error = $state('');
	let refresh = $state(0);
	let waiting = $state(false);
	const selected = $derived(printers.find((p) => p.id === plan?.id));
	const stale = $derived(selected && selected.version !== plan?.version);
	const items = $derived([
		{ value: 0, label: 'Как раньше' },
		...printers.map((p) => ({ value: p.id, label: nameOf(p) })),
		...(plan && !selected
			? [
					{
						value: plan.id,
						label: waiting ? 'Поиск принтера…' : 'Выбранный принтер недоступен',
						disabled: true
					}
				]
			: [])
	]);
	$effect(() => {
		void refresh;
		void app.labelUser;
		void app.labelScope;
		printers = [];
		error = '';
		waiting = false;
		if (!enabled) return;
		const c = new AbortController();
		waiting = true;
		untrack(() => availablePrinters(c.signal))
			.then(
				(data) => {
					if (!c.signal.aborted) printers = data.available;
				},
				(e) => {
					if (!c.signal.aborted) error = failure(e);
				}
			)
			.finally(() => {
				if (!c.signal.aborted) waiting = false;
			});
		return () => c.abort();
	});
	function select(id: number | null, automatic = false) {
		const account = accountForLabels();
		if (!account || id === null) return;
		const printer = printers.find((p) => p.id === id);
		if (id && (!enabled || !printer)) return;
		rememberRoute(account, printer ?? null, automatic);
	}
</script>

{#if enabled || plan}
	<Card>
		<div class="routing">
			<div class="line">
				<div class="picker">
					<Select
						label="Печатать наклейки MyWork"
						{items}
						bind:value={() => plan?.id ?? 0, (value) => select(value)}
					/>
				</div>
				{#if enabled}<Button
						icon={Refresh}
						variant="ghost"
						aria-label="Обновить принтеры"
						title="Обновить принтеры"
						disabled={waiting}
						onclick={() => refresh++}
					/>{/if}
			</div>
			<p>
				Для заказов и ячеек склада. Выбор сохраняется для вас на этом рабочем месте. Акты и PDF
				останутся без изменений.
			</p>
			{#if error}<Callout tone="warning">{error}</Callout>
			{:else if plan && !waiting && !selected}
				<Callout tone="warning"
					>Выбранный термопринтер недоступен. Проверьте права и общий доступ или выберите «Как
					раньше». Для наклеек остаются предпросмотр и PDF.</Callout
				>
			{:else if selected && plan}
				{#if stale}
					<Callout tone="warning"
						>Параметры принтера изменились. Проверьте рулон и при необходимости включите автопечать
						заново.</Callout
					>
				{/if}
				<div class="state">
					{rollDetails(selected.profile, selected.system)} · {printerStatus(selected)}
				</div>
				{#if isTauri()}
					<Switch
						label="Автопечать наклейки при приёме"
						disabled={!readyForAutomatic(selected) && (!plan.automatic || !!stale)}
						help={'После сохранения заказа сразу отправлять наклейку на «' +
							nameOf(selected) +
							'». При смене термопринтера потребуется новое согласие.'}
						bind:checked={
							() => !!plan?.automatic && !stale, (on) => select(selected?.id ?? null, on)
						}
					/>
					{#if !readyForAutomatic(selected)}
						<p>
							Чтобы включить автопечать, подключите принтер, устраните ошибку и обновите список.
						</p>
					{/if}
				{:else}
					<p>В браузере каждую отправку на термопринтер нужно подтвердить в предпросмотре.</p>
				{/if}
			{:else if enabled && !waiting && !printers.length}
				<p>
					Для печати с этого рабочего места подключите термопринтер в разделе «Этикетки» или
					попросите открыть общий доступ.
				</p>
			{/if}
		</div>
	</Card>
{/if}

<style>
	.routing {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
	}
	.line {
		display: flex;
		align-items: end;
		gap: var(--space-2);
		min-width: 0;
	}
	.picker {
		min-width: 0;
		flex: 1;
		max-width: 32rem;
	}
	p,
	.state {
		font-size: var(--text-sm);
		color: var(--text-3);
		margin: 0;
		max-width: 80ch;
	}
	.state {
		font-variant-numeric: tabular-nums;
		color: var(--text-2);
	}
</style>
